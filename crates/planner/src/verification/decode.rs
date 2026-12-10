use sdp_intents_engine::{blank_private_inputs, Chain};
use sdp_intents_spec::verify_args::VerifyArgsView;
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{Address, Implementation, Intent, Interface};

use crate::registry::{
    begin_intent_discriminator, scratch_address, version_address, REGISTRY_PROGRAM, VERSION_HEADER_LEN,
};
use crate::{Instruction, PlanError, Transaction};

use super::{
    DecodedVerify, RecipeAccounts, VerifyError, END_SCRATCH, FEE_PAYER, IMPLEMENTATION_VERSION, INTERFACE_VERSION,
    SCRATCH,
};

/// Every `begin_intent` of the transaction, in order. No segment may hold another `begin_intent`.
pub(super) fn decode_all(transaction: &Transaction) -> Result<Vec<DecodedVerify<'_>>, VerifyError> {
    let discriminator = begin_intent_discriminator();
    let verifies = transaction
        .instructions
        .iter()
        .enumerate()
        .filter(|(_, instruction)| {
            instruction.program == REGISTRY_PROGRAM && instruction.data.starts_with(&discriminator)
        })
        .map(|(position, instruction)| decode(transaction, position, instruction))
        .collect::<Result<Vec<_>, _>>()?;

    let nested = verifies.iter().find(|verify| {
        verifies.iter().any(|other| other.position != verify.position && verify.segment.contains(&other.position))
    });

    match nested {
        Some(verify) => Err(VerifyError::BadSegment(verify.position)),
        None => Ok(verifies),
    }
}

fn decode<'t>(
    transaction: &'t Transaction,
    position: usize,
    instruction: &'t Instruction,
) -> Result<DecodedVerify<'t>, VerifyError> {
    let bad = || VerifyError::BadBeginIntent(position);
    let args = VerifyArgsView::parse(&instruction.data).map_err(|_| bad())?;
    let asserted = args.layout.asserted().ok_or_else(bad)?;

    if instruction.accounts.get(FEE_PAYER).map(|meta| meta.address) != Some(transaction.fee_payer) {
        return Err(VerifyError::WrongFeePayer(position));
    }

    let built_start = position.checked_add(1).ok_or_else(bad)?;
    let built_end = built_start.checked_add(usize::from(args.layout.built())).ok_or_else(bad)?;
    let end = built_end.checked_add(usize::from(asserted)).ok_or_else(bad)?;

    if end > transaction.instructions.len() {
        return Err(VerifyError::BadSegment(position));
    }

    let end_call = transaction.instructions.get(built_end).filter(|end_call| is_end_intent(end_call));

    if asserted && end_call.is_none() {
        return Err(VerifyError::BadSegment(position));
    }

    check_scratch(transaction, position, instruction, end_call)?;

    Ok(DecodedVerify {
        position,
        instruction,
        intent: args.intent,
        outputs: args.outputs,
        bumps: args.bumps,
        rent_cap: args.layout.rent_cap_lamports(),
        expires_at: args.layout.expires_at(),
        flow: args.flow,
        nested: args.nested,
        segment: position..end,
        built: built_start..built_end,
        recipe_accounts: RecipeAccounts::Derived,
    })
}

/// `begin_intent` and its `end_intent` name the fee payer's scratch PDA. The registry writes and
/// closes the scratch account, so any other account there is one that the segment could close to
/// the payer.
fn check_scratch(
    transaction: &Transaction,
    position: usize,
    begin: &Instruction,
    end: Option<&Instruction>,
) -> Result<(), VerifyError> {
    let expected = scratch_address(&transaction.fee_payer)?;
    let names_scratch = |instruction: &Instruction, at: usize| {
        instruction.accounts.get(at).is_some_and(|meta| meta.address == expected)
    };

    match names_scratch(begin, SCRATCH) && end.is_none_or(|end| names_scratch(end, END_SCRATCH)) {
        true => Ok(()),
        false => Err(VerifyError::WrongScratch(position)),
    }
}

/// The registry's `end_intent`, which ends a segment whose intent keeps its assertions.
fn is_end_intent(instruction: &Instruction) -> bool {
    instruction.program == REGISTRY_PROGRAM && instruction.data == sdp_intents_spec::END_INTENT
}

/// An intent with no input blanked, and which of its inputs its implementation keeps private.
pub(super) struct WholeIntent {
    pub(super) bytes: Vec<u8>,
    pub(super) private_inputs: u64,
}

/// The whole intent that a `begin_intent` holds: its bytes, or for a private intent the one of
/// `known` whose private inputs blank to them. `None` until the version accounts are loaded.
pub(super) fn full_intent<C: Chain>(
    verify: &DecodedVerify<'_>,
    chain: &C,
    known: &[&[u8]],
) -> Result<Option<WholeIntent>, VerifyError> {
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
        return Ok(Some(WholeIntent { bytes: verify.intent.to_vec(), private_inputs }));
    }

    let blanks_to_onchain = |whole: &[u8]| {
        let mut blanked = whole.to_vec();
        blank_private_inputs(&mut blanked, &interface, &implementation).is_ok() && blanked == verify.intent
    };

    known
        .iter()
        .find(|whole| blanks_to_onchain(whole))
        .map(|whole| Some(WholeIntent { bytes: whole.to_vec(), private_inputs }))
        .ok_or(VerifyError::PrivateIntentUnknown(verify.position))
}

/// The document in a version account that the registry owns at the address of `id`.
pub(super) fn document<'c>(
    address: &Address,
    account: &sdp_intents_engine::AccountData<'c>,
    kind: DocumentKind,
    id: &sdp_intents_spec::wire::DocumentIdV1,
) -> Result<&'c [u8], VerifyError> {
    if *account.owner != REGISTRY_PROGRAM || version_address(kind, id)? != *address {
        return Err(VerifyError::NotAVersion(*address));
    }

    account.data.get(VERSION_HEADER_LEN..).ok_or(VerifyError::NotAVersion(*address))
}

pub(super) fn account(verify: &DecodedVerify<'_>, index: usize) -> Result<Address, VerifyError> {
    verify.instruction.accounts.get(index).map(|meta| meta.address).ok_or(VerifyError::BadBeginIntent(verify.position))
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
