//! Squads' compact message of a proposal's instructions (`squads_builder_layout::squads_message`). Each
//! intent of the proposal is one segment: its `verify_intent_v1`, then its instructions
//! (`DESIGN.md`, 4.7.1).

use alloc::vec::Vec;

use sdp_intents_builder::stated::{BuiltInstruction, CheckedSegment};
use sdp_intents_spec::{AccountRole, Address, REGISTRY_PROGRAM};
use squads_builder_layout::{squads_message_with_tables, LookupTable, SquadsMessageError, StoredCheck};

use crate::refusal::Refusal;

/// The accounts that every stored check names: the transaction, its binding signer, and the vault.
/// The stored message's other signers are the new accounts, Squads' ephemeral signers 1, 2, and so on.
pub struct StoredAccounts {
    pub(crate) transaction: Address,
    pub(crate) binding: Address,
    pub(crate) vault: Address,
    pub(crate) new_accounts: Vec<Address>,
}

/// A stated flow: its intent, which the first check holds, and its implementation's version
/// account, which each check names to derive its step.
pub struct StoredFlow<'f> {
    pub(crate) intent: &'f [u8],
    pub(crate) implementation: Address,
}

/// What every stored check of one proposal shares. `expires_at` is the proposer's expiry, or
/// `NO_EXPIRY`. The stored message loads keys from `tables`, and each check names them to read it.
pub struct StoredProposal<'p> {
    pub(crate) accounts: StoredAccounts,
    pub(crate) flow: Option<StoredFlow<'p>>,
    pub(crate) expires_at: u64,
    pub(crate) tables: &'p [LookupTable<'p>],
}

/// The compact message of the segments.
pub fn compile(segments: &[CheckedSegment], proposal: &StoredProposal<'_>) -> Result<Vec<u8>, Refusal> {
    let mut stored = Vec::new();

    for (position, segment) in segments.iter().enumerate() {
        let at = u8::try_from(stored.len()).map_err(|_| Refusal::TooLarge)?;
        stored.push(stored_check(segment, at, proposal, position == 0)?);
        stored.extend(segment.instructions.iter().cloned());
    }

    let accounts = &proposal.accounts;

    let signers: Vec<Address> =
        [accounts.vault, accounts.binding].into_iter().chain(accounts.new_accounts.iter().copied()).collect();

    match squads_message_with_tables(&stored, &signers, proposal.tables) {
        Ok(message) => Ok(message.bytes),
        Err(SquadsMessageError::NotMultisigSigner) => Err(Refusal::NotVaultSigner),
        Err(SquadsMessageError::UnusedTable) => Err(Refusal::UnusedTable),
        Err(
            SquadsMessageError::TooManyAccounts
            | SquadsMessageError::TooManyInstructions
            | SquadsMessageError::DataTooLong,
        ) => Err(Refusal::TooLarge),
    }
}

/// The segment's `verify_intent_v1` at position `at` of the stored message.
fn stored_check(
    segment: &CheckedSegment,
    at: u8,
    proposal: &StoredProposal<'_>,
    first: bool,
) -> Result<BuiltInstruction, Refusal> {
    let accounts = &proposal.accounts;
    let flow = proposal.flow.as_ref();
    let witness = match flow {
        Some(flow) if first => flow.intent,
        Some(_) | None => &[],
    };
    let roles: Vec<u8> = segment.named().map(|(_, role)| u8::from(role)).collect();
    let check = StoredCheck {
        at,
        built: u8::try_from(segment.instructions.len()).map_err(|_| Refusal::TooLarge)?,
        tables: u8::try_from(proposal.tables.len()).map_err(|_| Refusal::TooLarge)?,
        chain_len: u8::try_from(segment.chain.len()).map_err(|_| Refusal::TooLarge)?,
        guarded: u8::try_from(segment.guarded.len()).map_err(|_| Refusal::TooLarge)?,
        expires_at: proposal.expires_at,
        roles: &roles,
        intent: &segment.intent,
        outputs: &segment.outputs,
        bumps: &segment.bumps,
        builder_bumps: &segment.builder_bumps,
        witness,
    };
    let readonly = |address: &Address| (*address, AccountRole::Readonly);
    let own =
        [readonly(&accounts.transaction), (accounts.binding, AccountRole::ReadonlySigner), readonly(&REGISTRY_PROGRAM)];
    let payers = [(accounts.vault, AccountRole::ReadonlySigner); 2];
    let passed: Vec<(Address, AccountRole)> = own
        .into_iter()
        .chain(proposal.tables.iter().map(|table| readonly(&table.address)))
        .chain(flow.map(|flow| readonly(&flow.implementation)))
        .chain(payers)
        .chain(segment.indexes_and_versions.iter().map(readonly))
        .chain(segment.chain.iter().chain(&segment.guarded).map(readonly))
        .chain(segment.others().iter().map(readonly))
        .collect();

    let addresses: Vec<Address> = passed.iter().map(|(address, _)| *address).collect();

    Ok(BuiltInstruction {
        program: Address(crate::ID.to_bytes()),
        data: check.write(&addresses).map_err(|_| Refusal::TooLarge)?,
        accounts: passed,
    })
}
