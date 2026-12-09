//! Squads' compact message of a proposal's instructions (`squads_builder_layout::squads_message`). Each
//! intent of the proposal is one segment: its `verify_intent_v1`, then its instructions, then the
//! registry's `end_intent` when the intent keeps its assertions (`DESIGN.md`, 4.7.1).

use alloc::vec::Vec;

use sdp_intents_builder::stated::{BuiltInstruction, CheckedSegment};
use sdp_intents_guards::{guarded_addresses, Meta};
use sdp_intents_spec::{AccountRole, Address, END_INTENT, REGISTRY_PROGRAM};
use squads_builder_layout::{squads_message_with_tables, LookupTable, SquadsMessageError, StoredCheck};

use crate::refusal::Refusal;

/// The accounts that every stored check names: the transaction, its binding signer, and the vault.
/// The binding signer also holds the intent scratch account while a segment runs, because Squads signs for it
/// only while it executes the transaction. The stored message's other signers are the new accounts,
/// Squads' ephemeral signers 1, 2, and so on.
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
/// `NO_EXPIRY`, and `rent_cap` the most that the vault spends on new accounts in each segment. The
/// stored message loads keys from `tables`, and each check names them to read it.
pub struct StoredProposal<'p> {
    pub(crate) accounts: StoredAccounts,
    pub(crate) flow: Option<StoredFlow<'p>>,
    pub(crate) expires_at: u64,
    pub(crate) rent_cap: u64,
    pub(crate) tables: &'p [LookupTable<'p>],
}

/// The compact message of the segments.
pub fn compile(segments: &[CheckedSegment], proposal: &StoredProposal<'_>) -> Result<Vec<u8>, Refusal> {
    if segments.iter().any(|segment| !segment.asserted) {
        return Err(Refusal::AssertionsRequired);
    }

    let mut stored = Vec::new();

    for (position, segment) in segments.iter().enumerate() {
        let at = u8::try_from(stored.len()).map_err(|_| Refusal::TooLarge)?;
        stored.push(stored_check(segment, at, proposal, position == 0)?);
        stored.extend(segment.instructions.iter().cloned());

        stored.push(end_intent(segment, &proposal.accounts));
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

/// Each segment's guarded accounts with the roles that Squads runs it with. Squads gives each
/// account its role in the whole message, so an account that one segment writes is writable in
/// every segment, and `begin_inner_intent` guards it there too. The vault pays, so its role is not raised.
pub fn guard_raised_writes(segments: &mut [CheckedSegment], vault: &Address) {
    let written: Vec<Address> = segments
        .iter()
        .flat_map(CheckedSegment::named)
        .filter(|(address, role)| role.writable() && address != vault)
        .map(|(address, _)| address)
        .collect();

    for segment in segments.iter_mut().filter(|segment| segment.asserted) {
        let named = segment.named().map(|(address, role)| {
            let role = match written.contains(&address) {
                true => role.union(AccountRole::Writable),
                false => role,
            };

            Meta { address, role }
        });
        segment.guarded = guarded_addresses(named.collect::<Vec<_>>(), vault);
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
        asserted: true,
        tables: u8::try_from(proposal.tables.len()).map_err(|_| Refusal::TooLarge)?,
        chain_len: u8::try_from(segment.chain.len()).map_err(|_| Refusal::TooLarge)?,
        guarded: u8::try_from(segment.guarded.len()).map_err(|_| Refusal::TooLarge)?,
        expires_at: proposal.expires_at,
        rent_cap: proposal.rent_cap,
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
    let payers = [(accounts.vault, AccountRole::WritableSigner), (accounts.vault, AccountRole::ReadonlySigner)];
    let scratch = [(accounts.binding, AccountRole::WritableSigner), readonly(&SYSTEM_PROGRAM)];
    let passed: Vec<(Address, AccountRole)> = own
        .into_iter()
        .chain(proposal.tables.iter().map(|table| readonly(&table.address)))
        .chain(flow.map(|flow| readonly(&flow.implementation)))
        .chain(payers)
        .chain(segment.indexes_and_versions.iter().map(readonly))
        .chain(scratch)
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

/// The registry's `end_intent` after a segment: the vault takes the scratch account's rent back,
/// and the guards read the guarded accounts. The vault comes first, so the guarded accounts leave
/// it out.
fn end_intent(segment: &CheckedSegment, accounts: &StoredAccounts) -> BuiltInstruction {
    let fixed = [(accounts.vault, AccountRole::WritableSigner), (accounts.binding, AccountRole::WritableSigner)];
    let guarded = segment.guarded.iter().filter(|address| **address != accounts.vault);
    let guarded = guarded.map(|address| (*address, AccountRole::Readonly));

    BuiltInstruction {
        program: REGISTRY_PROGRAM,
        accounts: fixed.into_iter().chain(guarded).collect(),
        data: END_INTENT.to_vec(),
    }
}

const SYSTEM_PROGRAM: Address = Address([0; 32]);
