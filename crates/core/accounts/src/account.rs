//! Accounts of other programs, read in place. Each layout struct has alignment 1 and starts with
//! its discriminator, so a reader casts the account data without a copy.
//!
//! An accounts struct states what each account is. [`Loaded`] proves the type of an account, and
//! [`AddressOnly`] states that the program reads only the address. A program reads the other
//! accounts, such as those that a builder asked for, through [`data`] and [`read`].
//!
//! A program asks [`is_uninitialized`] whether an account exists, never its lamports. Anyone can
//! send lamports to an address before a program creates an account there. The runtime then counts
//! the address as an account, and every create still allocates and assigns over the lamports.

use core::marker::PhantomData;
use core::ops::Deref;

use anchor_lang::{AnchorAccount, IdlAccountType};
use bytemuck::Pod;
use pinocchio::account::{AccountView, Ref};
use pinocchio::address::Address;
use pinocchio::error::ProgramError;

use crate::SYSTEM;

/// An account type of another program.
pub trait ProgramAccount {
    const OWNER: Address;
    /// The first bytes of the data, such as an Anchor discriminator.
    const DISCRIMINATOR: &'static [u8];
}

/// What [`Loaded`] proves about an account. `matches` must test the account. An account that the
/// program does not check has its own type, such as [`AddressOnly`].
pub trait AccountKind {
    fn matches(account: &AccountView) -> bool;
}

/// The data of a program's account type starts with its discriminator.
impl<T: ProgramAccount> AccountKind for T {
    fn matches(account: &AccountView) -> bool {
        data::<T>(account).is_some()
    }
}

/// An account that is a `T`, or that no program created yet.
impl<T: AccountKind> AccountKind for Option<T> {
    fn matches(account: &AccountView) -> bool {
        is_uninitialized(account) || T::matches(account)
    }
}

/// An account that is a `T`. It holds no borrow, so one account can fill two fields.
pub struct Loaded<T>(AccountView, PhantomData<T>);

impl<T: ProgramAccount> Loaded<T> {
    pub fn data(&self) -> Result<AccountData<'_, T>, ProgramError> {
        data::<T>(&self.0).ok_or(ProgramError::InvalidAccountData)
    }

    pub fn read(&self) -> Result<Ref<'_, T>, ProgramError>
    where
        T: Pod,
    {
        read::<T>(&self.0).ok_or(ProgramError::InvalidAccountData)
    }
}

impl<T: ProgramAccount> Loaded<Option<T>> {
    /// The data of the account, or `None` for an account that no program created yet.
    pub fn data_created(&self) -> Option<AccountData<'_, T>> {
        data::<T>(&self.0)
    }

    /// The account's `T`, or `None` for an account that no program created yet.
    pub fn read_created(&self) -> Option<Ref<'_, T>>
    where
        T: Pod,
    {
        read::<T>(&self.0)
    }
}

impl<T: AccountKind> AnchorAccount for Loaded<T> {
    type Data = AccountView;

    fn load(view: AccountView) -> Result<Self, ProgramError> {
        T::matches(&view).then_some(Self(view, PhantomData)).ok_or(ProgramError::InvalidAccountData)
    }

    fn account(&self) -> &AccountView {
        &self.0
    }
}

impl<T> Deref for Loaded<T> {
    type Target = AccountView;

    fn deref(&self) -> &AccountView {
        &self.0
    }
}

impl<T> IdlAccountType for Loaded<T> {}

/// The impls of an account type that proves nothing and dereferences only to its address.
macro_rules! address_account {
    ($account:ident) => {
        impl ::anchor_lang::AnchorAccount for $account {
            type Data = ::pinocchio::address::Address;

            fn load(view: ::pinocchio::account::AccountView) -> Result<Self, ::pinocchio::error::ProgramError> {
                Ok(Self(view))
            }

            fn account(&self) -> &::pinocchio::account::AccountView {
                &self.0
            }
        }

        impl $account {
            pub fn address(&self) -> &::pinocchio::address::Address {
                self.0.address()
            }
        }

        impl ::core::ops::Deref for $account {
            type Target = ::pinocchio::address::Address;

            fn deref(&self) -> &::pinocchio::address::Address {
                self.0.address()
            }
        }

        impl ::anchor_lang::IdlAccountType for $account {}
    };
}

/// An account whose address the program names, and whose data and owner it does not read. A builder
/// receives a signer of its instructions this way, because the registry passes it without a signature.
pub struct AddressOnly(AccountView);

address_account!(AddressOnly);

/// An account that pays SOL. Any program can own it, because a program can sign for a wallet.
pub struct SolPayer(AccountView);

address_account!(SolPayer);

impl SolPayer {
    #[allow(clippy::disallowed_methods, reason = "the balance pays, and does not tell whether the account exists")]
    pub fn sol_balance(&self) -> u64 {
        // allow-account-check: no Anchor type reads a balance
        self.0.lamports()
    }
}

/// An account of any program, whose data is not checked. Only the resolver of a transfer hook reads
/// the data, as bytes that a hook's meta names.
pub struct UncheckedDataAccount(AccountView);

address_account!(UncheckedDataAccount);

/// The data of an account that `T::OWNER` owns, which starts with `T::DISCRIMINATOR`.
pub struct AccountData<'a, T>(Ref<'a, [u8]>, PhantomData<T>);

impl<T> Deref for AccountData<'_, T> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

/// The data of `account`, or `None` when `T::OWNER` does not own it or its data is not a `T`.
#[allow(clippy::disallowed_methods, reason = "this is the typed loader")]
pub fn data<T: ProgramAccount>(account: &AccountView) -> Option<AccountData<'_, T>> {
    // allow-account-check: this is the typed loader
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

/// The System program owns `account`, and it has no data: no program created an account there.
pub fn is_uninitialized(account: &AccountView) -> bool {
    // allow-account-check: this is the test of existence that the account types use
    account.owned_by(&SYSTEM) && account.data_len() == 0
}
