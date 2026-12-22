//! The `registry.execute` that a vault transaction stores (`DESIGN.md`, 4.7.1). A proposal stores it, a
//! vote and an execution find it, and the `storedIntent` read returns it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_spec::invocation::nested_call::StoredExecute;
use intents_spec::{Address, REGISTRY_PROGRAM};

use crate::message::LoadedInstruction;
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

    /// A vote's `expiresAt` and `rentCap` outputs. Each is absent when it bounds nothing.
    pub fn vote_outputs(&self) -> Vec<u8> {
        let expires_at = (self.expires_at() != NO_EXPIRY).then_some(self.expires_at());
        let rent_cap = (self.rent_cap() > 0).then_some(self.rent_cap());

        [option(expires_at), option(rent_cap)].concat()
    }
}

/// A vote's `expiresAt` and `rentCap` outputs for a transaction of another form: both absent.
pub const NO_VOTE_OUTPUTS: [u8; 2] = [0, 0];

fn option(value: Option<u64>) -> Vec<u8> {
    match value {
        Some(value) => [&[1][..], &value.to_le_bytes()].concat(),
        None => alloc::vec![0],
    }
}
