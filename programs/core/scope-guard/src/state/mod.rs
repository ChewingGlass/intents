//! The guard's accounts, and the registry scope that it reads.

use anchor_lang::prelude::*;
use intents_spec::registry::scope::{GUARD_CONFIG_SEED, GUARD_COUNTER_SEED};
use intents_spec::{Address as SpecAddress, REGISTRY_PROGRAM};

mod config;
mod counter;
mod registry_scope;

pub use config::*;
pub use counter::*;
pub use registry_scope::*;

pub const REGISTRY: Address = Address::new_from_array(REGISTRY_PROGRAM.0);
pub const VERSION: u8 = 1;
pub const MAX_MINTS: usize = 8;
pub const MAX_TIMINGS: usize = 8;
pub const MAX_SCHEDULED: usize = 8;
pub const MAX_TRACKED: usize = 64;
pub const MAX_SCHEDULE_WINDOW_SECONDS: u32 = 30 * 24 * 60 * 60;

const _: () = assert!(MAX_SCHEDULE_WINDOW_SECONDS > 0);

pub fn address(view: &AccountView) -> SpecAddress {
    SpecAddress(view.address().to_bytes())
}

pub fn config_address(scope: &Address) -> Address {
    Address::find_program_address(&[GUARD_CONFIG_SEED, scope.as_ref()], &crate::ID).0
}

pub fn counter_address(scope: &Address, wallet: &Address) -> Address {
    Address::find_program_address(&[GUARD_COUNTER_SEED, scope.as_ref(), wallet.as_ref()], &crate::ID).0
}
