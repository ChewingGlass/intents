//! The `registry.execute` that a vault transaction stores (`DESIGN.md`, 4.7.1). A proposal stores it, a
//! vote and an execution find it, and the `storedIntent` read returns it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::{Build, Meta};
use intents_engine::StoredCall;
use intents_spec::invocation::nested_call::StoredExecute;
use intents_spec::{Address, REGISTRY_PROGRAM};

use crate::message::{LoadedInstruction, LoadedMessage, StoredMessage};
use crate::refusal::{Refusal, Stop};

/// The `expires_at` of a stored `execute` that never expires.
pub const NO_EXPIRY: u64 = u64::MAX;

/// A stored `execute` whose fee payer and rent payer are the vault. The multisig signs only for the
/// vault, so no other payer can run it.
pub struct VaultExecute<'d> {
    pub data: &'d [u8],
    args: StoredExecute<'d>,
}

impl<'d> VaultExecute<'d> {
    /// `accounts` are the accounts of the instruction that `data` is for.
    pub fn new(data: &'d [u8], accounts: impl Iterator<Item = Address>, vault: &Address) -> Option<Self> {
        let pays = accounts.take(2).eq([*vault, *vault]);

        pays.then(|| StoredExecute::parse(data).ok()).flatten().map(|args| Self { data, args })
    }

    /// The stored `execute`, when it is all that the message holds.
    pub fn stored(instructions: &[LoadedInstruction<'d>], vault: &Address) -> Option<Self> {
        let [instruction] = instructions else { return None };

        let accounts = instruction.accounts.iter().map(|key| key.address);

        (instruction.program == REGISTRY_PROGRAM).then(|| Self::new(instruction.data, accounts, vault)).flatten()
    }

    pub fn intent(&self) -> &'d [u8] {
        self.args.step().intent
    }

    pub fn rent_cap(&self) -> u64 {
        self.args.step().rent_cap
    }

    pub fn expires_at(&self) -> u64 {
        self.args.expires_at()
    }

    /// The registry refuses the `execute` after its expiry, so an action on it is too late.
    pub fn check_unexpired(&self) -> core::result::Result<(), Stop> {
        let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| Refusal::Expired)?;

        match self.expires_at() > now {
            true => Ok(()),
            false => Err(Refusal::Expired.into()),
        }
    }
}

/// A stored message, and the `execute` that is all it holds. A message of another form has none.
pub struct StoredForm<'d> {
    message: &'d [u8],
    loaded: LoadedMessage<'d>,
    pub execute: Option<VaultExecute<'d>>,
}

impl<'d> StoredForm<'d> {
    /// Each of `messages`, which `vault` signs for. The lookup tables that they load keys from take
    /// one `MoreAccounts` round.
    pub fn read_all(
        build: &mut Build<'_>,
        messages: &[&'d [u8]],
        vault: &Address,
    ) -> core::result::Result<Vec<Self>, Stop> {
        let stored =
            messages.iter().map(|bytes| StoredMessage::read(bytes)).collect::<core::result::Result<Vec<_>, _>>()?;
        let mut tables: Vec<_> = stored.iter().flat_map(StoredMessage::lookup_tables).collect();
        tables.sort_unstable();
        tables.dedup();
        let tables = build.require_accounts(&tables)?;

        messages
            .iter()
            .zip(stored)
            .map(|(message, stored)| {
                let loaded = stored.load(tables)?;
                let execute = VaultExecute::stored(&loaded.instructions()?, vault);

                Ok(Self { message, loaded, execute })
            })
            .collect()
    }

    /// The `intent` output of the message, which the registry compares with a nested call.
    pub fn intent_output(&self) -> [u8; 32] {
        match &self.execute {
            Some(execute) => StoredCall::Execute(execute.data).output(),
            None => StoredCall::Unchecked(self.message).output(),
        }
    }

    pub fn execute_metas(&self) -> Vec<Meta> {
        self.loaded.execute_metas()
    }
}

/// A vote's `expiresAt` and `rentCap` outputs: the earliest expiry and the sum of the rent caps. Each
/// is absent when it bounds nothing, and both are absent when a message has another form.
pub fn bounds_outputs(stored: &[StoredForm<'_>]) -> Vec<u8> {
    let executes: Vec<_> = stored.iter().map(|form| form.execute.as_ref()).collect::<Option<_>>().unwrap_or_default();
    let expires_at = executes.iter().map(|execute| execute.expires_at()).min().filter(|time| *time != NO_EXPIRY);
    let rent_cap = executes.iter().map(|execute| execute.rent_cap()).fold(0, u64::saturating_add);

    [option(expires_at), option((rent_cap > 0).then_some(rent_cap))].concat()
}

fn option(value: Option<u64>) -> Vec<u8> {
    match value {
        Some(value) => [&[1][..], &value.to_le_bytes()].concat(),
        None => alloc::vec![0],
    }
}
