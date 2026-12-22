//! The account types that the accounts structs of the programs name, and the upgradeable loader's
//! account states. The immutable text verifiers and the builder library share them, so this crate
//! holds no builder code. `intents_builder` exports each item again.

#![no_std]

pub mod account;
pub mod loader;

use pinocchio::address::Address;

pub const SYSTEM: Address = Address::new_from_array([0; 32]);
