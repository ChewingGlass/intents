//! The guard's accounts, and the registry scope that it reads.

use core::ops::{Deref, DerefMut};

use anchor_lang::accounts::{SlabInit, SlabSchema};
use anchor_lang::prelude::*;
use bytemuck::{Pod, Zeroable};
use intents_spec::registry::scope::{GUARD_CONFIG_SEED, GUARD_COUNTER_SEED};
use intents_spec::{Address as SpecAddress, REGISTRY_PROGRAM};

use crate::error::GuardError;

mod config;
mod counter;
mod registry_scope;

pub use config::*;
pub use counter::*;
pub use registry_scope::*;

pub const REGISTRY: Address = Address::new_from_array(REGISTRY_PROGRAM.0);
/// The PDA `[EXECUTOR_SEED, crate::ID]` of the registry. It signs both hooks.
pub const EXECUTOR: Address = anchor_lang::address!("BwABKHKwuMKZnqagRGk7keWdHnkL62KJNKHWpwdVk162");
pub const VERSION: u8 = 1;
pub const MAX_MINTS: usize = 8;
pub const MAX_TIMINGS: usize = 8;
pub const MAX_SCHEDULED: usize = 8;
pub const MAX_TRACKED: usize = 64;
pub const MAX_SCHEDULE_WINDOW_SECONDS: u32 = 30 * 24 * 60 * 60;

const _: () = assert!(MAX_SCHEDULE_WINDOW_SECONDS > 0);

pub type Config = Account<Valid<ConfigV1>>;
pub type Counter = Account<Valid<CounterV1>>;

/// An account of this program that this version of the program wrote.
pub trait Versioned {
    fn is_valid(&self) -> bool;
}

/// A `T` that loads only when [`Versioned::is_valid`] holds, so no instruction reads an account of
/// another version.
#[repr(transparent)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Valid<T>(T);

impl<T: SlabSchema + Pod + Versioned> SlabSchema for Valid<T> {
    const DATA_OFFSET: usize = T::DATA_OFFSET;
    const MIN_DATA_LEN: usize = T::MIN_DATA_LEN;

    fn validate(view: &AccountView, data: &[u8]) -> core::result::Result<(), ProgramError> {
        T::validate(view, data)?;
        let header =
            data.get(T::DATA_OFFSET..T::MIN_DATA_LEN).and_then(|bytes| bytemuck::try_from_bytes::<T>(bytes).ok());
        require!(header.is_some_and(T::is_valid), GuardError::WrongVersion);

        Ok(())
    }
}

impl<T: SlabInit> SlabInit for Valid<T> {
    type Params<'a> = T::Params<'a>;

    fn create_and_initialize<'a>(
        payer: &AccountView,
        account: &AccountView,
        space: usize,
        params: &Self::Params<'a>,
        signer_seeds: Option<&[&[u8]]>,
        payer_signer_seeds: Option<&[&[u8]]>,
    ) -> core::result::Result<(), ProgramError> {
        T::create_and_initialize(payer, account, space, params, signer_seeds, payer_signer_seeds)
    }
}

impl<T> Deref for Valid<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Valid<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T> anchor_lang::IdlAccountType for Valid<T> {}

pub fn address(view: &AccountView) -> SpecAddress {
    SpecAddress(view.address().to_bytes())
}

pub fn config_address(scope: &Address) -> Address {
    Address::find_program_address(&[GUARD_CONFIG_SEED, scope.as_ref()], &crate::ID).0
}

pub fn counter_address(scope: &Address, wallet: &Address) -> Address {
    Address::find_program_address(&[GUARD_COUNTER_SEED, scope.as_ref(), wallet.as_ref()], &crate::ID).0
}

#[cfg(test)]
mod tests {
    use intents_spec::registry::guard_hook::EXECUTOR_SEED;

    use super::*;

    #[test]
    fn the_executor_is_the_registry_pda_of_this_guard() {
        let derived = Address::find_program_address(&[EXECUTOR_SEED, crate::ID.as_ref()], &REGISTRY);

        assert_eq!(derived, (EXECUTOR, 254));
    }
}
