//! Accounts of other programs, read in place. Each layout struct has alignment 1 and starts with
//! its discriminator, so a reader casts the account data without a copy.
//!
//! An Anchor constraint fails the instruction. A builder must instead report an account that is
//! absent or of another type, as a refusal or as a state. The layouts are also not Anchor's.
//!
//! A builder asks [`slot`] whether an account exists, never its lamports. Anyone can send lamports
//! to an address before a program creates an account there. The runtime then counts the address as
//! an account, and every create still allocates and assigns over the lamports.

use core::marker::PhantomData;
use core::ops::Deref;

use bytemuck::Pod;
use pinocchio::account::{AccountView, Ref};
use pinocchio::address::Address;

use crate::programs::SYSTEM;

/// An account type of another program.
pub trait ProgramAccount {
    const OWNER: Address;
    /// The first bytes of the data, such as an Anchor discriminator.
    const DISCRIMINATOR: &'static [u8];
}

/// The data of an account that `T::OWNER` owns, which starts with `T::DISCRIMINATOR`.
pub struct AccountData<'a, T>(Ref<'a, [u8]>, PhantomData<T>);

impl<T> Deref for AccountData<'_, T> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

/// The data of `account`, or `None` when `T::OWNER` does not own it or its data is not a `T`.
pub fn data<T: ProgramAccount>(account: &AccountView) -> Option<AccountData<'_, T>> {
    if !account.owned_by(&T::OWNER) {
        return None;
    }

    let data = account.try_borrow().ok()?;

    data.starts_with(T::DISCRIMINATOR).then_some(AccountData(data, PhantomData))
}

/// `account` as `T`, read in place, or `None` when `T::OWNER` does not own it or its data is not a
/// `T`. A longer account is valid, because a program can grow an account.
pub fn read<T: ProgramAccount + Pod>(account: &AccountView) -> Option<Ref<'_, T>> {
    let AccountData(data, _) = data::<T>(account)?;

    Ref::filter_map(data, |data| bytemuck::try_from_bytes(data.get(..size_of::<T>())?).ok()).ok()
}

/// What an account holds, as its program sees it. A caller handles each of the three states.
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum Slot<T> {
    /// The System program owns the account, and it has no data. Its lamports do not count.
    Uninitialized,
    Initialized(T),
    /// Another program owns the account, or its data is not the type that the caller expects.
    Foreign,
}

/// `account` as a `T`, or the state that stops it being one.
pub fn slot<T: ProgramAccount + Pod>(account: &AccountView) -> Slot<Ref<'_, T>> {
    if is_uninitialized(account) {
        return Slot::Uninitialized;
    }

    read::<T>(account).map_or(Slot::Foreign, Slot::Initialized)
}

/// The System program owns `account`, and it has no data: no program created an account there.
pub fn is_uninitialized(account: &AccountView) -> bool {
    account.owned_by(&SYSTEM) && account.data_len() == 0
}
