//! The guards of an intent's postconditions. A guard bounds a value of an account that the span can
//! change. `execute` builds the guards from the account state before the span, keeps them in memory,
//! and evaluates them against the state after the span. The planner builds the same snapshot to
//! refuse a plan that the registry refuses.
//!
//! The bounds come from the postconditions and the rent cap only, not from a simulation, so a
//! program can build them too.
//!
//! Limits, which the planner and `execute` both refuse:
//!
//! 1. A token outflow or inflow is bounded on one token account of the owner, so an owner with two
//!    accounts of one mint in the span fails.
//! 2. A token inflow to an owner with no account of the mint must reach the owner's associated
//!    token account, which the span creates.
//! 3. `invokesOnly` has no account state, so no guard checks it.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

#[cfg(test)]
mod attacks;
mod controlled;
mod coverage;
mod delegation;
mod fresh;
#[cfg(test)]
mod generated;
mod guard;
mod guards;
mod kinds;
mod lamports;
mod received;
mod snapshot;

#[cfg(not(target_os = "solana"))]
use core::fmt;

use alloc::vec::Vec;

use intents_engine::EngineError;
use intents_spec::{AccountRole, Address};

#[cfg(not(target_os = "solana"))]
pub use controlled::declared_authorities_hold;
pub use controlled::{controlled_by, sol_controller};
pub use guard::Guard;
pub use guards::GuardedAccount;
pub use lamports::sol_held;
pub use received::HoldingBefore;
pub use snapshot::Snapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardError {
    Engine(EngineError),
    /// An owner has more than one token account of a bounded mint in the span.
    SeveralAccounts,
    /// No guarded account can receive a bounded inflow.
    NoInflowAccount,
    /// A bound does not fit in its integer.
    Overflow,
    /// A guarded value changed by less than its bound allows, or an authority changed.
    Violated,
    /// An inflow names a token account that a `closes` postcondition closes, which then holds
    /// nothing.
    InflowToClosed,
    ConflictingDelegation,
    /// A remote span writes an account of a known kind whose data does not parse as that kind, or
    /// of a declared kind whose layout the guards cannot pin.
    UnsupportedAccount,
}

impl From<EngineError> for GuardError {
    fn from(error: EngineError) -> Self {
        Self::Engine(error)
    }
}

#[cfg(not(target_os = "solana"))]
impl fmt::Display for GuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Engine(error) => write!(f, "{error}"),
            Self::SeveralAccounts => f.write_str("an owner has more than one token account of a bounded mint"),
            Self::NoInflowAccount => f.write_str("no account that the span changes can receive the inflow"),
            Self::Overflow => f.write_str("a bound does not fit in its integer"),
            Self::Violated => f.write_str("a postcondition does not hold after the span"),
            Self::InflowToClosed => f.write_str("an inflow names a token account that the span closes"),
            Self::ConflictingDelegation => f.write_str("delegation postconditions disagree for this owner and mint"),
            Self::UnsupportedAccount => f.write_str("a remote span writes a known kind that the guards cannot read"),
        }
    }
}

#[cfg(not(target_os = "solana"))]
impl core::error::Error for GuardError {}

/// An account of an instruction, with its role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meta {
    pub address: Address,
    pub role: AccountRole,
}

/// An account that an instruction of the span names, with its role there. The registry names each
/// account by its passed view, and the planner by its address.
pub trait NamedAccount: Copy {
    fn address(&self) -> &Address;
    fn role(&self) -> AccountRole;
}

impl NamedAccount for Meta {
    fn address(&self) -> &Address {
        &self.address
    }

    fn role(&self) -> AccountRole {
        self.role
    }
}

/// The accounts that sign in the span, each once: every account that an instruction names as a
/// signer, and the fee payer.
pub fn span_signers<N: NamedAccount>(named: impl IntoIterator<Item = N>, fee_payer: &Address) -> Vec<Address> {
    let named = named.into_iter();
    let mut signers = Vec::with_capacity(named.size_hint().0.saturating_add(1));
    signers.push(*fee_payer);

    named.filter(|account| account.role().signer()).fold(signers, |mut signers, account| {
        if !signers.contains(account.address()) {
            signers.push(*account.address());
        }

        signers
    })
}

/// The accounts that the span can change, each once, in the order that the instructions name them
/// writable. A call runs with the roles of its build, and the runtime refuses a change to an account
/// that the call names readonly or does not name, also in a nested call. The fee payer is no exception.
pub fn guarded_accounts<N: NamedAccount>(named: impl IntoIterator<Item = N>) -> Vec<N> {
    let named = named.into_iter();
    let capacity = named.size_hint().0;

    named.filter(|account| account.role().writable()).fold(Vec::with_capacity(capacity), |mut guarded, account| {
        if !guarded.iter().any(|known: &N| known.address() == account.address()) {
            guarded.push(account);
        }

        guarded
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(byte: u8, role: AccountRole) -> Meta {
        Meta { address: Address([byte; 32]), role }
    }

    /// Each writable account once, in the order of its first writable name, and each signer once
    /// after the fee payer.
    #[test]
    fn names_each_guarded_account_and_signer_once() {
        let named = [
            meta(1, AccountRole::Readonly),
            meta(2, AccountRole::Writable),
            meta(1, AccountRole::WritableSigner),
            meta(2, AccountRole::WritableSigner),
            meta(3, AccountRole::ReadonlySigner),
        ];

        let guarded: Vec<Address> = guarded_accounts(named).iter().map(|meta| meta.address).collect();
        assert_eq!(guarded, [Address([2; 32]), Address([1; 32])]);
        assert_eq!(
            span_signers(named, &Address([9; 32])),
            [Address([9; 32]), Address([1; 32]), Address([2; 32]), Address([3; 32])]
        );
    }
}
