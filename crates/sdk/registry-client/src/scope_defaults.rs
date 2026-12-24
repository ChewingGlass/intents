//! The scope defaults that the registry admin writes, the own scope that anyone creates from them,
//! and the minimum version age that a scope's authority sets.

use intents_spec::registry::scope::{own_scope_seeds, SCOPE_CHANGE_SEED, SCOPE_DEFAULTS_SEED};
use intents_spec::Address;

use crate::instructions::{instruction, readonly, writable, writable_signer, SYSTEM_PROGRAM};
use crate::{borsh_bytes, config_address, find_program_address, RegistryError, RegistryInstruction, REGISTRY_PROGRAM};

pub fn scope_defaults_address() -> Result<Address, RegistryError> {
    find_program_address(&[SCOPE_DEFAULTS_SEED], &REGISTRY_PROGRAM)
}

/// The scope of a wallet whose system wallet is `owner`.
pub fn own_scope_address(owner: &Address) -> Result<Address, RegistryError> {
    find_program_address(&own_scope_seeds(owner), &REGISTRY_PROGRAM)
}

/// Writes the scope defaults: the maximum message age and one entry without limits for each rule.
/// The registry admin signs and pays.
pub fn set_scope_defaults(
    admin: &Address,
    maximum_age: u32,
    rules: &[&str],
) -> Result<RegistryInstruction, RegistryError> {
    let accounts = vec![
        readonly(&config_address()?),
        writable_signer(admin),
        writable(&scope_defaults_address()?),
        readonly(&SYSTEM_PROGRAM),
    ];

    Ok(instruction("set_scope_defaults", &[&maximum_age.to_le_bytes(), &rule_entries(rules)?], accounts))
}

/// A borsh `Vec` of scope entries, one without limits and pins for each rule.
pub(crate) fn rule_entries(rules: &[&str]) -> Result<Vec<u8>, RegistryError> {
    let count = u32::try_from(rules.len()).map_err(|_| RegistryError::DocumentTooLarge)?;
    let entries = rules
        .iter()
        .map(|rule| Ok([borsh_bytes(rule.as_bytes()).ok_or(RegistryError::DocumentTooLarge)?, vec![0; 6]].concat()))
        .collect::<Result<Vec<_>, RegistryError>>()?;

    Ok([count.to_le_bytes().to_vec(), entries.concat()].concat())
}

/// The borsh tag of `ScopeUpdate::SetMinimumVersionAge`.
const SET_MINIMUM_VERSION_AGE: u8 = 9;

/// Sets the minimum version age of `scope`, in slots. Its authority signs and pays. A lower minimum
/// waits for the scope's loosening delay.
pub fn set_minimum_version_age(
    scope: &Address,
    authority: &Address,
    slots: u64,
) -> Result<RegistryInstruction, RegistryError> {
    let pending = find_program_address(&[SCOPE_CHANGE_SEED, &scope.0], &REGISTRY_PROGRAM)?;
    let accounts = vec![writable(scope), writable_signer(authority), readonly(&SYSTEM_PROGRAM), writable(&pending)];

    Ok(instruction("update_scope", &[&[SET_MINIMUM_VERSION_AGE], &slots.to_le_bytes()], accounts))
}

/// Creates the own scope of `owner` from the scope defaults. The owner does not sign.
pub fn create_own_scope(payer: &Address, owner: &Address) -> Result<RegistryInstruction, RegistryError> {
    let accounts = vec![
        writable_signer(payer),
        readonly(owner),
        readonly(&scope_defaults_address()?),
        writable(&own_scope_address(owner)?),
        readonly(&SYSTEM_PROGRAM),
    ];

    Ok(instruction("create_own_scope", &[], accounts))
}
