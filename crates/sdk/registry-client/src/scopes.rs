//! A scope that its creator makes, the updates that a wallet setup sends, and the config and the
//! registration of the scope guard. A guard instruction goes to the guard program that the caller
//! names, so its `RegistryInstruction` holds only the accounts and the data.

use core::num::{NonZeroU32, NonZeroU64};

use intents_spec::registry::scope::{GUARD_CONFIG_SEED, GUARD_COUNTER_SEED, SCOPE_CHANGE_SEED, SCOPE_SEED};
use intents_spec::Address;

use crate::instructions::{instruction, readonly, writable, writable_signer, SYSTEM_PROGRAM};
use crate::scope_defaults::rule_entries;
use crate::{find_program_address, RegistryError, RegistryInstruction, REGISTRY_PROGRAM};

/// The guard config: a version, the mint and timing counts, 5 reserved bytes, the scope, then
/// `GUARD_MAX_MINTS` mint rules of 48 bytes and `GUARD_MAX_TIMINGS` timing rules of 40 bytes.
pub const GUARD_CONFIG_LEN: usize = 8 + 32 + GUARD_MAX_MINTS * GUARD_MINT_RULE_LEN + GUARD_MAX_TIMINGS * 40;
const GUARD_MAX_MINTS: usize = 8;
const GUARD_MAX_TIMINGS: usize = 8;
const GUARD_MINT_RULE_LEN: usize = 48;
const GUARD_CONFIG_VERSION: u8 = 1;
const GUARD_MODE_AMOUNT: u8 = 1;

/// The tags of the registry's `ScopeUpdate`, in the order of its variants.
const ADD_GUARD: u8 = 3;
const SET_AUTHORITY: u8 = 7;
const SET_MINIMUM_VERSION_AGE: u8 = 9;

/// An editable scope.
const EDITABLE: u8 = 0;

pub fn scope_address(creator: &Address, index: u16) -> Result<Address, RegistryError> {
    find_program_address(&[SCOPE_SEED, &creator.0, &index.to_le_bytes()], &REGISTRY_PROGRAM)
}

/// Creates the editable scope `index` of `creator`, with one entry without limits for each rule.
/// The creator signs and pays.
pub fn create_scope(
    creator: &Address,
    index: u16,
    authority: &Address,
    maximum_age: u32,
    rules: &[&str],
) -> Result<RegistryInstruction, RegistryError> {
    let accounts = vec![writable_signer(creator), writable(&scope_address(creator, index)?), readonly(&SYSTEM_PROGRAM)];
    let args: [&[u8]; 5] =
        [&index.to_le_bytes(), &authority.0, &[EDITABLE], &maximum_age.to_le_bytes(), &rule_entries(rules)?];

    Ok(instruction("scope_create", &args, accounts))
}

/// The updates of `update_scope` that a wallet setup and an owner send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeUpdate {
    AddGuard {
        program: Address,
        config: Address,
    },
    SetAuthority(Address),
    /// A version waits `version_seconds` after its release, and a builder deploy waits
    /// `builder_slots`. A lower minimum of either waits for the scope's loosening delay.
    SetMinimumVersionAge {
        version_seconds: u64,
        builder_slots: u64,
    },
}

/// Changes `scope`. Its authority signs and pays the rent of a pending loosening.
pub fn update_scope(
    scope: &Address,
    authority: &Address,
    update: ScopeUpdate,
) -> Result<RegistryInstruction, RegistryError> {
    let pending = find_program_address(&[SCOPE_CHANGE_SEED, &scope.0], &REGISTRY_PROGRAM)?;
    let accounts = vec![writable(scope), writable_signer(authority), readonly(&SYSTEM_PROGRAM), writable(&pending)];
    let args = match update {
        ScopeUpdate::AddGuard { program, config } => [&[ADD_GUARD][..], &program.0, &config.0].concat(),
        ScopeUpdate::SetAuthority(next) => [&[SET_AUTHORITY][..], &next.0].concat(),
        ScopeUpdate::SetMinimumVersionAge { version_seconds, builder_slots } => {
            [&[SET_MINIMUM_VERSION_AGE][..], &version_seconds.to_le_bytes(), &builder_slots.to_le_bytes()].concat()
        }
    };

    Ok(instruction("update_scope", &[&args], accounts))
}

/// The config of `guard` for `scope`, and the counter of `wallet` under it.
pub fn guard_config_address(guard: &Address, scope: &Address) -> Result<Address, RegistryError> {
    find_program_address(&[GUARD_CONFIG_SEED, &scope.0], guard)
}

pub fn guard_counter_address(guard: &Address, scope: &Address, wallet: &Address) -> Result<Address, RegistryError> {
    find_program_address(&[GUARD_COUNTER_SEED, &scope.0, &wallet.0], guard)
}

/// Writes the guard's config of `scope` with one rule: at most `limit` lamports of SOL in each
/// `window`. The scope authority signs and pays.
pub fn configure_sol_cap(
    authority: &Address,
    scope: &Address,
    config: &Address,
    window: NonZeroU32,
    limit: NonZeroU64,
) -> RegistryInstruction {
    let header = [GUARD_CONFIG_VERSION, 1, 0, 0, 0, 0, 0, 0];
    let sol = [&[0; 32][..], &window.get().to_le_bytes(), &[GUARD_MODE_AMOUNT, 0, 0, 0], &limit.get().to_le_bytes()];
    let vacant = [0; GUARD_CONFIG_LEN - 40 - GUARD_MINT_RULE_LEN];
    let accounts = vec![writable_signer(authority), readonly(scope), writable(config), readonly(&SYSTEM_PROGRAM)];

    instruction("configure", &[&header, &scope.0, &sol.concat(), &vacant], accounts)
}

/// Registers `wallet` with the guard config of `scope`. Anyone may register, and `payer` pays.
pub fn register_with_guard(
    payer: &Address,
    scope: &Address,
    config: &Address,
    wallet: &Address,
    counter: &Address,
) -> RegistryInstruction {
    let accounts = vec![
        writable_signer(payer),
        readonly(scope),
        readonly(config),
        readonly(wallet),
        writable(counter),
        readonly(&SYSTEM_PROGRAM),
    ];

    instruction("register", &[], accounts)
}

const _: () = assert!(GUARD_CONFIG_LEN == 744);
