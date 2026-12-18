//! The accounts of a request, as the program reads them. The program checks each account's owner
//! and data. This crate reads only the facts below.

pub use intents_spec::registry::scope::GuardTarget;
use intents_spec::registry::scope::Scope;
use solana_address::Address;
use solana_program_error::ProgramError;

/// An account that the transaction passed to `Verify` or `BeginFlowStep` for a span.
#[derive(Clone, Copy)]
pub struct PassedAccount {
    pub address: Address,
    pub executable: bool,
    pub writable: bool,
    pub new_signer: bool,
}

/// The registry scope that governs the wallet, and the four accounts of its guard, if it has one.
#[derive(Clone, Copy)]
pub struct ScopeRoles {
    pub scope: Option<Address>,
    pub guard: Option<[Address; 4]>,
}

impl ScopeRoles {
    /// The scope, then the guard's accounts, as a `BeginFlowStep` lists them.
    pub fn addresses(&self) -> impl Iterator<Item = &Address> + Clone {
        self.scope.iter().chain(self.guard.iter().flatten())
    }
}

/// The first guard that the scope in `data` names, if it names one. The v1 hooks call only that
/// guard, until the cutover moves Vector onto the v2 hooks.
pub fn scope_guard(data: &[u8]) -> Result<Option<GuardTarget>, ProgramError> {
    let scope = Scope::parse(data).map_err(|_| ProgramError::InvalidAccountData)?;
    let guards = scope.header.guards().map_err(|_| ProgramError::InvalidAccountData)?;

    Ok(guards.first().copied())
}
