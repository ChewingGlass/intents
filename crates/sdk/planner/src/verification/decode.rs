use intents_engine::{blank_private_inputs, Chain};
use intents_spec::builder::{IndexedInstructions, PassedAccountIndex};
use intents_spec::invocation::execute_args::{ExecuteArgsView, StepView};
use intents_spec::invocation::nested_call::{NestedCallView, NESTED_DOCUMENT_ACCOUNTS};
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Implementation, IntentVersions, Interface, SpecError, Versioned, EXECUTE};

use crate::registry::{version_address, REGISTRY_PROGRAM, VERSION_HEADER_LEN};
use crate::{AccountMeta, Instruction, PlanError, Transaction};

use super::chained::ChainedSource;
use super::{CallBook, DecodedVerify, RecipeAccounts, VerifyError, IMPLEMENTATION_VERSION, INTERFACE_VERSION};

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
    let principal = args.principal.map(|slot| remaining.get(slot.position()).map(|meta| meta.address));
    let book = CallBook {
        book: args.book,
        principal: principal.map(|found| found.ok_or(VerifyError::BadExecute(position))).transpose()?,
    };

    args.steps.iter().try_fold(Vec::new(), |earlier, step| {
        let decoded = decode_step(position, *step, args.expires_at, payers, remaining, book)?;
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
    book: CallBook,
) -> Result<DecodedVerify<'t>, VerifyError> {
    let bad = || VerifyError::BadExecute(position);

    let own = step.accounts.iter().map(|at| remaining.get(usize::from(*at)).copied().ok_or_else(bad));
    let own: Vec<AccountMeta> = own.collect::<Result<_, _>>()?;

    Ok(DecodedVerify {
        position,
        nested: nested_calls(&step, &own).ok_or_else(bad)?,
        accounts: [payers.fee, payers.rent].into_iter().chain(own).collect(),
        intent: step.intent,
        outputs: step.outputs,
        rent_cap: step.rent_cap,
        expires_at,
        supplied: step.supplied,
        chained: Vec::new(),
        recipe_accounts: RecipeAccounts::Derived,
        book,
    })
}

/// Each nested call of `step` with the version accounts among the four document accounts that it
/// adds to `own`, the step's accounts. They sit before the builder's program data.
fn nested_calls<'t>(step: &StepView<'t>, own: &[AccountMeta]) -> Option<Vec<Versioned<'t>>> {
    let calls = NestedCallView::list(step.nested_calls).ok()?;
    let end = own.len().checked_sub(step.builder_program_data.count())?;
    let start = end.checked_sub(calls.len().checked_mul(NESTED_DOCUMENT_ACCOUNTS)?)?;
    let (documents, _) = own.get(start..end)?.as_chunks::<NESTED_DOCUMENT_ACCOUNTS>();
    let versioned = |(call, [_, _, interface, implementation]): (NestedCallView<'t>, &[AccountMeta; 4])| Versioned {
        versions: IntentVersions { interface: interface.address, implementation: implementation.address },
        bytes: call.data,
    };

    Some(calls.into_iter().zip(documents).map(versioned).collect())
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
    let interface_version = account(verify, INTERFACE_VERSION)?;
    let implementation_version = account(verify, IMPLEMENTATION_VERSION)?;

    let (Some(interface), Some(implementation)) =
        (chain.account(&interface_version), chain.account(&implementation_version))
    else {
        return Ok(None);
    };

    let interface = document(&interface_version, &interface, DocumentKind::Interface)?;
    let implementation = document(&implementation_version, &implementation, DocumentKind::Implementation)?;
    let interface = Interface::parse(interface).map_err(PlanError::from)?;
    let implementation = Implementation::parse(implementation).map_err(PlanError::from)?;

    let private_inputs = implementation.private_inputs().map_err(PlanError::from)?;

    if private_inputs.is_empty() {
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

/// The document of `kind` in a version account that the registry owns at the address of the
/// document's id.
pub(super) fn document<'c>(
    address: &Address,
    account: &intents_engine::AccountData<'c>,
    kind: DocumentKind,
) -> Result<&'c [u8], VerifyError> {
    let not_a_version = || VerifyError::NotAVersion(*address);
    let document = account.data.get(VERSION_HEADER_LEN..).filter(|_| *account.owner == REGISTRY_PROGRAM);
    let document = document.ok_or_else(not_a_version)?;
    let id = match kind {
        DocumentKind::Interface => Interface::parse_published(document).map(|interface| *interface.id()),
        DocumentKind::Implementation => {
            Implementation::parse_published(document).map(|implementation| *implementation.id())
        }
        DocumentKind::Intent | DocumentKind::GuardConfig | DocumentKind::GuardCounter | DocumentKind::Circuit => {
            Err(SpecError::WrongKind)
        }
    };

    match version_address(kind, &id.map_err(|_| not_a_version())?)? == *address {
        true => Ok(document),
        false => Err(not_a_version()),
    }
}

pub(super) fn account(verify: &DecodedVerify<'_>, index: usize) -> Result<Address, VerifyError> {
    verify.accounts.get(index).map(|meta| meta.address).ok_or(VerifyError::BadExecute(verify.position))
}

/// The version accounts of the step's interface and implementation.
pub(super) fn versions(verify: &DecodedVerify<'_>) -> Result<IntentVersions, VerifyError> {
    Ok(IntentVersions {
        interface: account(verify, INTERFACE_VERSION)?,
        implementation: account(verify, IMPLEMENTATION_VERSION)?,
    })
}
