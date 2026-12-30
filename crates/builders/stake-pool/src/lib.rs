//! The epoch update of an SPL stake pool, as transactions that only a fee payer signs.
//!
//! The stake pool program refuses a deposit until the pool's update ran in the current epoch, and
//! anyone can run the update. It is `UpdateValidatorListBalance` over the whole validator list, then
//! `UpdateStakePoolBalance` and `CleanupRemovedValidatorEntries`. It names two stake accounts for
//! each validator, so a pool of many validators needs several transactions. Upstream's CLI and
//! JavaScript client send it in transactions of its own before the deposit, and so does the
//! service for a Vector text whose deposit and update do not fit one transaction.

mod layout;
mod update;

use intents_spec::Address;

pub use update::{epoch_update, update_due, validator_list_address, PoolAccounts};

/// `SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy`.
pub const SPL_STAKE_POOL: Address =
    Address(solana_address::Address::from_str_const("SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy").to_bytes());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolError {
    NotAPool,
    NotAValidatorList,
    /// No bump puts a stake account of the pool off the curve.
    NoStakeAddress,
}

impl core::fmt::Display for PoolError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::NotAPool => "the account is not an SPL stake pool",
            Self::NotAValidatorList => "the account is not the validator list of an SPL stake pool",
            Self::NoStakeAddress => "no bump puts a stake account of the pool off the curve",
        })
    }
}

impl std::error::Error for PoolError {}
