use intents_engine::{blank_private_inputs, Chain};
use intents_spec::builder::{IndexedInstructions, PassedAccountIndex};
use intents_spec::invocation::execute_args::{ExecuteArgsView, StepView};
use intents_spec::invocation::nested_call::NestedCallView;
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Implementation, Intent, Interface, SpecError, EXECUTE};

use crate::registry::{version_address, REGISTRY_PROGRAM, VERSION_HEADER_LEN};
use crate::{AccountMeta, Instruction, PlanError, Transaction};

use super::chained::ChainedSource;
use super::{DecodedVerify, RecipeAccounts, VerifyError, IMPLEMENTATION_VERSION, INTERFACE_VERSION};

/// Every step of every `execute` of the transaction, in order.
pub(super) fn decode_all(transaction: &Transaction) -> Result<Vec<DecodedVerify<'_>>, VerifyError> {
    let executes =
        transaction.instructions.iter().enumerate().filter(|(_, instruction)| {
            instruction.program == REGISTRY_PROGRAM && instruction.data.starts_with(&EXECUTE)
        });
    let steps = executes.map(|(position, instruction)| {
        match instruction.accounts.first().map(|meta| meta.address) == Some(transaction.fee_payer) {
            true => decode(position, instruction),
            false => Err(VerifyError::WrongFeePayer(position)),
        }
    });

    Ok(steps.collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect())
}

/// Each step of the `execute` at `position`, with its accounts looked up by their positions.
pub(super) fn decode(position: usize, instruction: &Instruction) -> Result<Vec<DecodedVerify<'_>>, VerifyError> {
    let data = instruction.data.strip_prefix(&EXECUTE[..]);
    let args = data.map(ExecuteArgsView::parse).and_then(Result::ok).ok_or(VerifyError::BadExecute(position))?;

    decode_steps(position, &args, &instruction.accounts)
}

/// Each step of `args`, the arguments of an `execute` whose accounts are `accounts`.
pub(super) fn decode_steps<'t>(
    position: usize,
    args: &ExecuteArgsView<'t>,
    accounts: &[AccountMeta],
) -> Result<Vec<DecodedVerify<'t>>, VerifyError> {
    let [fee_payer, rent_payer, _system, remaining @ ..] = accounts else {
        return Err(VerifyError::BadExecute(position));
    };
    let payers = StepPayers { fee: *fee_payer, rent: *rent_payer };

    args.steps.iter().try_fold(Vec::new(), |earlier, step| {
        let decoded = decode_step(position, *step, args.expires_at, payers, remaining)?;
        let chained = step.chained.into_iter().flatten().map(|reference| ChainedSource::of(*reference, &earlier));
        let chained = chained.collect::<Option<Vec<_>>>().ok_or(VerifyError::BadExecute(position))?;

        Ok(earlier.into_iter().chain([DecodedVerify { chained, ..decoded }]).collect())
    })
}

/// The payers that start a step's accounts.
#[derive(Clone, Copy)]
pub(super) struct StepPayers {
    pub(super) fee: AccountMeta,
    pub(super) rent: AccountMeta,
}

/// `step` with its accounts looked up in `remaining` by their positions, and with no chained input.
pub(super) fn decode_step<'t>(
    position: usize,
    step: StepView<'t>,
    expires_at: u64,
    payers: StepPayers,
    remaining: &[AccountMeta],
) -> Result<DecodedVerify<'t>, VerifyError> {
    let bad = || VerifyError::BadExecute(position);

    let own = step.accounts.iter().map(|at| remaining.get(usize::from(*at)).copied().ok_or_else(bad));

    Ok(DecodedVerify {
        position,
        accounts: [Ok(payers.fee), Ok(payers.rent)].into_iter().chain(own).collect::<Result<_, _>>()?,
        intent: step.intent,
        outputs: step.outputs,
        bumps: step.bumps,
        rent_cap: step.rent_cap,
        expires_at,
        nested: nested_data(step.nested_calls).map_err(|_| bad())?,
        supplied: step.supplied,
        chained: Vec::new(),
        recipe_accounts: RecipeAccounts::Derived,
    })
}

fn nested_data(nested_calls: &[u8]) -> Result<Vec<&[u8]>, SpecError> {
    Ok(NestedCallView::list(nested_calls)?.into_iter().map(|nested| nested.data).collect())
}

/// `IndexedInstructions` over `accounts`, as instructions.
pub(super) fn indexed_instructions(
    bytes: &[u8],
    accounts: &[AccountMeta],
    bad: impl Fn() -> VerifyError,
) -> Result<Vec<Instruction>, VerifyError> {
    let address = |index: PassedAccountIndex| index.of(accounts).map(|meta| meta.address).ok_or_else(&bad);

    IndexedInstructions::parse(bytes)
        .map_err(|_| bad())?
        .map(|instruction| {
            let instruction = instruction.map_err(|_| bad())?;
            let metas = instruction
                .accounts
                .iter()
                .map(|meta| Ok(AccountMeta { address: address(meta.account)?, role: meta.role().map_err(|_| bad())? }));

            Ok(Instruction {
                program: address(instruction.program)?,
                accounts: metas.collect::<Result<Vec<_>, VerifyError>>()?,
                data: instruction.data.to_vec(),
            })
        })
        .collect()
}

/// The whole intent that a step holds: its bytes, or for a private intent the one of
/// `known` whose private inputs blank to them. `None` until the version accounts are loaded.
pub(super) fn full_intent<C: Chain>(
    verify: &DecodedVerify<'_>,
    chain: &C,
    known: &[&[u8]],
) -> Result<Option<Vec<u8>>, VerifyError> {
    let bad = || VerifyError::BadExecute(verify.position);
    let intent = Intent::parse(verify.intent).map_err(|_| bad())?;
    let interface_version = account(verify, INTERFACE_VERSION)?;
    let implementation_version = account(verify, IMPLEMENTATION_VERSION)?;

    let (Some(interface), Some(implementation)) =
        (chain.account(&interface_version), chain.account(&implementation_version))
    else {
        return Ok(None);
    };

    let interface = document(&interface_version, &interface, DocumentKind::Interface, intent.interface())?;
    let implementation =
        document(&implementation_version, &implementation, DocumentKind::Implementation, intent.implementation())?;
    let interface = Interface::parse(interface).map_err(PlanError::from)?;
    let implementation = Implementation::parse(implementation).map_err(PlanError::from)?;

    let private_inputs = implementation.private_inputs().map_err(PlanError::from)?;

    if private_inputs == 0 {
        return Ok(Some(verify.intent.to_vec()));
    }

    let blanks_to_onchain = |whole: &[u8]| {
        let mut blanked = whole.to_vec();
        blank_private_inputs(&mut blanked, &interface, &implementation).is_ok() && blanked == verify.intent
    };

    known
        .iter()
        .find(|whole| blanks_to_onchain(whole))
        .map(|whole| Some(whole.to_vec()))
        .ok_or(VerifyError::PrivateIntentUnknown(verify.position))
}

/// The document in a version account that the registry owns at the address of `id`.
pub(super) fn document<'c>(
    address: &Address,
    account: &intents_engine::AccountData<'c>,
    kind: DocumentKind,
    id: &intents_spec::wire::DocumentIdV1,
) -> Result<&'c [u8], VerifyError> {
    if *account.owner != REGISTRY_PROGRAM || version_address(kind, id)? != *address {
        return Err(VerifyError::NotAVersion(*address));
    }

    account.data.get(VERSION_HEADER_LEN..).ok_or(VerifyError::NotAVersion(*address))
}

pub(super) fn account(verify: &DecodedVerify<'_>, index: usize) -> Result<Address, VerifyError> {
    verify.accounts.get(index).map(|meta| meta.address).ok_or(VerifyError::BadExecute(verify.position))
}
