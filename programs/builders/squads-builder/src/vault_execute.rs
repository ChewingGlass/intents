//! The `registry.execute` that a vault transaction stores (`DESIGN.md`, 4.7.1). A proposal stores it, a
//! vote finds it, and the `storedIntent` read returns it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::{Build, Meta};
use intents_engine::StoredCall;
use intents_message::MessageKey;
use intents_spec::invocation::nested_call::StoredExecute;
use intents_spec::{Address, IntentVersions, Versioned, REGISTRY_PROGRAM};

use crate::message::{LoadedInstruction, LoadedMessage};
use crate::refusal::{Refusal, Stop};
use crate::squads::SquadsSigners;

/// The `expires_at` of a stored `execute` that never expires.
pub const NO_EXPIRY: u64 = u64::MAX;

/// A stored `execute` whose fee payer and rent payer are the vault. The multisig signs only for the
/// vault, so no other payer can run it. `versions` are the version accounts that its step names.
pub struct VaultExecute<'d> {
    pub data: &'d [u8],
    pub versions: IntentVersions,
    args: StoredExecute<'d>,
}

impl<'d> VaultExecute<'d> {
    /// `accounts` are the accounts of the instruction that `data` is for.
    pub fn new(data: &'d [u8], accounts: &[MessageKey], vault: &Address) -> Option<Self> {
        let pays = accounts.iter().take(2).map(|key| key.address).eq([*vault, *vault]);
        let args = pays.then(|| StoredExecute::parse(data).ok()).flatten()?;
        let [interface, implementation] =
            args.version_indexes()?.map(|index| accounts.get(index).map(|key| key.address));
        let versions = IntentVersions { interface: interface?, implementation: implementation? };

        Some(Self { data, versions, args })
    }

    /// The stored `execute`, when it is all that the message holds.
    pub fn stored(instructions: &[LoadedInstruction<'d>], vault: &Address) -> Option<Self> {
        let [instruction] = instructions else { return None };

        (instruction.program == REGISTRY_PROGRAM)
            .then(|| Self::new(instruction.data, &instruction.accounts, vault))
            .flatten()
    }

    /// The stored intent with its version accounts, as a stated intent input holds it.
    pub fn intent(&self) -> Vec<u8> {
        Versioned { versions: self.versions, bytes: self.args.step().intent }.to_vec()
    }

    /// The instruction data with the version accounts before it, as a read outputs the call.
    pub fn call(&self) -> Vec<u8> {
        Versioned { versions: self.versions, bytes: self.data }.to_vec()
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
    /// Each of `messages`, which `vault` signs for.
    pub fn read_all(
        build: &mut Build<'_>,
        messages: &[&'d [u8]],
        vault: &Address,
    ) -> core::result::Result<Vec<Self>, Stop> {
        let loaded = LoadedMessage::read_all(build, messages)?;

        messages
            .iter()
            .zip(loaded)
            .map(|(message, loaded)| {
                let execute = VaultExecute::stored(&loaded.instructions()?, vault);

                Ok(Self { message, loaded, execute })
            })
            .collect()
    }

    /// The `intent` output of the message, which the registry compares with a nested call.
    pub fn intent_output(&self) -> [u8; 32] {
        match &self.execute {
            Some(execute) => StoredCall::Execute { data: execute.data, versions: &execute.versions }.output(),
            None => StoredCall::Unchecked(self.message).output(),
        }
    }

    /// The accounts that Squads needs to execute the message.
    pub fn execute_metas(&self, signers: &SquadsSigners) -> core::result::Result<Vec<Meta>, Refusal> {
        self.loaded.execute_metas(signers)
    }
}

/// What a vote outputs about the stored messages: what each one calls, the earliest expiry, and the
/// sum of the rent caps. The expiry and the rent cap are absent when they bound nothing, and both are
/// absent when a message has another form.
pub struct StoredCalls {
    pub transactions: Vec<[u8; 32]>,
    pub expires_at: Option<u64>,
    pub rent_cap: Option<u64>,
}

impl StoredCalls {
    /// An `execute` past its expiry refuses the vote.
    pub fn of(stored: &[StoredForm<'_>]) -> core::result::Result<Self, Stop> {
        stored.iter().filter_map(|form| form.execute.as_ref()).try_for_each(VaultExecute::check_unexpired)?;

        let executes: Vec<_> =
            stored.iter().map(|form| form.execute.as_ref()).collect::<Option<_>>().unwrap_or_default();
        let rent_cap = executes.iter().map(|execute| execute.rent_cap()).fold(0, u64::saturating_add);

        Ok(Self {
            transactions: stored.iter().map(StoredForm::intent_output).collect(),
            expires_at: executes.iter().map(|execute| execute.expires_at()).min().filter(|time| *time != NO_EXPIRY),
            rent_cap: (rent_cap > 0).then_some(rent_cap),
        })
    }
}
