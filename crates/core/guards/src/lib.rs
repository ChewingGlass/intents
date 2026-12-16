//! The guards of an intent's postconditions. A guard bounds a value of an account that the span can
//! change. `begin_intent` builds the guards from the account state before the span and writes them
//! as a snapshot to the registry's intent scratch account. `end_intent` evaluates the snapshot
//! against the state after the span, and the planner builds the same snapshot to refuse a plan
//! that the registry refuses.
//!
//! ```text
//! [begin_intent: write the snapshot] [built × N] [end_intent: evaluate it, then close it]
//! ```
//!
//! The bounds come from the postconditions and the rent cap only, not from a simulation, so a
//! program can build them too.
//!
//! Limits, which the planner and `begin_intent` both refuse:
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
mod guard;
mod guards;
mod kinds;
mod lamports;
mod snapshot;

#[cfg(not(target_os = "solana"))]
use core::fmt;

use alloc::vec::Vec;

use intents_engine::EngineError;
use intents_spec::{AccountRole, Address};

#[cfg(not(target_os = "solana"))]
pub use controlled::declared_authorities_hold;
pub use controlled::{known_native_kind, sol_controllers};
pub use guard::Guard;
pub use guards::GuardedAccount;
pub use lamports::sol_held;
pub use snapshot::SnapshotView;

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
    /// The snapshot's bytes do not parse.
    BadSnapshot,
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
            Self::BadSnapshot => f.write_str("the guard snapshot does not parse"),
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

/// The accounts that sign in the span, each once: every account that an instruction names as a
/// signer, and the fee payer.
pub fn span_signers(named: impl IntoIterator<Item = Meta>, fee_payer: &Address) -> Vec<Address> {
    named.into_iter().filter(|meta| meta.role.signer()).map(|meta| meta.address).fold(
        alloc::vec![*fee_payer],
        |mut signers, address| {
            if !signers.contains(&address) {
                signers.push(address);
            }

            signers
        },
    )
}

/// The accounts that the span can change, each once, in the order that the instructions name them:
/// every account that an instruction names writable, and the fee payer, which the runtime makes
/// writable everywhere.
pub fn guarded_addresses(named: impl IntoIterator<Item = Meta>, fee_payer: &Address) -> Vec<Address> {
    let named: Vec<Meta> = named.into_iter().collect();
    let changeable = |address: &Address| {
        address == fee_payer || named.iter().any(|meta| meta.address == *address && meta.role.writable())
    };

    named.iter().map(|meta| meta.address).fold(Vec::new(), |mut addresses, address| {
        if changeable(&address) && !addresses.contains(&address) {
            addresses.push(address);
        }

        addresses
    })
}
