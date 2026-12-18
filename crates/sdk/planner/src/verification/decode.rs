use intents_engine::{blank_private_inputs, Chain};
use intents_spec::builder::{IndexedInstructions, PassedAccountIndex};
use intents_spec::invocation::execute_args::ExecuteArgsView;
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Implementation, Intent, Interface, EXECUTE};

use crate::registry::{version_address, REGISTRY_PROGRAM, VERSION_HEADER_LEN};
use crate::{AccountMeta, Instruction, PlanError, Transaction};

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
    let bad = || VerifyError::BadBeginIntent(position);
    let args = instruction.data.get(EXECUTE.len()..).map(ExecuteArgsView::parse).ok_or_else(bad)?.map_err(|_| bad())?;
    let [fee_payer, rent_payer, _system, remaining @ ..] = instruction.accounts.as_slice() else { return Err(bad()) };

    args.steps()
        .map(|step| {
            let step = step.map_err(|_| bad())?;
            let own = step.accounts.iter().map(|at| remaining.get(usize::from(*at)).copied().ok_or_else(bad));

            Ok(DecodedVerify {
                position,
                accounts: [Ok(*fee_payer), Ok(*rent_payer)].into_iter().chain(own).collect::<Result<_, _>>()?,
                intent: step.intent,
                outputs: step.outputs,
                bumps: step.bumps,
                rent_cap: step.rent_cap,
                expires_at: args.expires_at,
                nested: step.nested().map_err(|_| bad())?,
                supplied: step.supplied,
                segment: position..position.saturating_add(1),
                recipe_accounts: RecipeAccounts::Derived,
            })
        })
        .collect()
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
    let bad = || VerifyError::BadBeginIntent(verify.position);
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
    verify.accounts.get(index).map(|meta| meta.address).ok_or(VerifyError::BadBeginIntent(verify.position))
}

/// Reads borsh arguments from the front of the data.
pub(super) struct Reader<'d>(pub(super) &'d [u8]);

impl<'d> Reader<'d> {
    pub(super) fn array<const N: usize>(&mut self) -> Option<&'d [u8; N]> {
        let (array, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;

        Some(array)
    }

    pub(super) fn take(&mut self, len: usize) -> Option<&'d [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;

        Some(taken)
    }

    /// A borsh `Vec<u8>`.
    pub(super) fn bytes(&mut self) -> Option<&'d [u8]> {
        let (len, rest) = self.0.split_first_chunk::<4>()?;
        let (bytes, rest) = rest.split_at_checked(usize::try_from(u32::from_le_bytes(*len)).ok()?)?;
        self.0 = rest;

        Some(bytes)
    }
}
