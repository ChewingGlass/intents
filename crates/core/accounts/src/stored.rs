//! Accounts that hold a document or a list after an Anchor header: a `Slab<H, u8>` whose byte tail
//! the program reads in place, and an account that a handler may create. The registry and the scope
//! guard store their documents this way.

use core::ops::Deref;

use anchor_lang::accounts::{AccountInitialize, Slab, SlabInit, SlabSchema};
use anchor_lang::prelude::*;
use anchor_lang::{AccountRealloc, AnchorAccount};
use bytemuck::Pod;

use crate::account::is_uninitialized;

pub type TailAccount<H> = Slab<H, u8>;

/// The bytes before the tail.
pub const fn tail_offset<H: SlabSchema + Pod>() -> usize {
    TailAccount::<H>::space_for(0)
}

/// An `A`, or an address where no program created an account yet. It loads the account once.
pub enum MaybeCreated<A> {
    Existing(A),
    Missing(AccountView),
}

impl<A: AnchorAccount> AnchorAccount for MaybeCreated<A> {
    type Data = AccountView;

    fn load(view: AccountView) -> core::result::Result<Self, ProgramError> {
        match is_uninitialized(&view) {
            true => Ok(Self::Missing(view)),
            false => A::load(view).map(Self::Existing),
        }
    }

    fn load_mut(view: AccountView) -> core::result::Result<Self, ProgramError> {
        match is_uninitialized(&view) {
            true => Ok(Self::Missing(view)),
            false => A::load_mut(view).map(Self::Existing),
        }
    }

    fn account(&self) -> &AccountView {
        match self {
            Self::Existing(account) => account.account(),
            Self::Missing(view) => view,
        }
    }

    fn exit(&mut self) -> ProgramResult {
        match self {
            Self::Existing(account) => account.exit(),
            Self::Missing(_) => Ok(()),
        }
    }
}

impl<A: AnchorAccount> Deref for MaybeCreated<A> {
    type Target = AccountView;

    fn deref(&self) -> &AccountView {
        self.account()
    }
}

impl<A> anchor_lang::IdlAccountType for MaybeCreated<A> {}

impl<A> MaybeCreated<A> {
    pub fn existing(&self) -> Option<&A> {
        match self {
            Self::Existing(account) => Some(account),
            Self::Missing(_) => None,
        }
    }
}

impl<A: AccountInitialize + AnchorAccount> MaybeCreated<A> {
    /// The account, created by `program` with `space` bytes when no program created it yet.
    /// Anchor's `init_if_needed` refuses an existing account whose size differs from `space`.
    pub fn get_or_create(
        &mut self,
        payer: &Signer,
        space: usize,
        seeds: &[&[u8]],
        program: &Address,
    ) -> Result<&mut A> {
        if let Self::Missing(view) = self {
            *self = Self::Existing(create(view, payer, space, seeds, program)?);
        }

        match self {
            Self::Existing(account) => Ok(account),
            Self::Missing(_) => Err(ProgramError::UninitializedAccount),
        }
    }
}

pub fn create<A: AccountInitialize>(
    view: &AccountView,
    payer: &Signer,
    space: usize,
    seeds: &[&[u8]],
    program: &Address,
) -> Result<A> {
    A::create_and_initialize(payer.account(), view, space, program, &Default::default(), Some(seeds), None)
}

/// Writes the tail's length, which Anchor sets only one item at a time.
fn write_tail_len<H: SlabSchema + Pod>(view: &AccountView, tail_len: u32) -> Result<()> {
    let mut written = *view;
    #[allow(clippy::disallowed_methods, reason = "`Slab` sets the length of a tail only one item at a time")]
    let mut data = written.try_borrow_mut()?;
    let len = data.get_mut(..tail_offset::<H>()).and_then(<[u8]>::last_chunk_mut);
    let len = len.ok_or(ProgramError::InvalidAccountData)?;
    *len = tail_len.to_le_bytes();

    Ok(())
}

/// Creates `view` with `header` and a tail of `tail_len` zero bytes.
pub fn create_with_tail<H: SlabInit + SlabSchema + Pod>(
    view: &AccountView,
    payer: &Signer,
    header: H,
    tail_len: usize,
    seeds: &[&[u8]],
    program: &Address,
) -> Result<TailAccount<H>> {
    let tail_len = u32::try_from(tail_len).map_err(|_| ProgramError::ArithmeticOverflow)?;
    let space = TailAccount::<H>::try_space_for(tail_len)?;
    *create::<TailAccount<H>>(view, payer, space, seeds, program)? = header;
    write_tail_len::<H>(view, tail_len)?;

    TailAccount::load_mut(*view)
}

/// Gives the tail `tail_len` bytes. `payer` funds the bytes that the account grows by, and takes the
/// rent of the bytes that it loses. A new byte is zero. The `Slab` holds the borrow of the data, so
/// the length changes through its own methods, one pushed byte at a time.
pub fn resize_tail<H: SlabSchema + Pod>(account: &mut TailAccount<H>, tail_len: usize, payer: &Signer) -> Result<()> {
    let len = u32::try_from(tail_len).map_err(|_| ProgramError::ArithmeticOverflow)?;
    let space = TailAccount::<H>::try_space_for(len)?;
    account.truncate(tail_len);
    account.realloc_account(space, *payer.account(), true)?;
    let added = tail_len.saturating_sub(account.len());

    (0..added).try_for_each(|_| account.try_push(0))
}

/// Inserts `items` at position `at` of the tail. The items from `at` move up. `payer` funds the bytes
/// that the account grows by.
pub fn insert<H: SlabSchema + Pod, T: Pod>(
    account: &mut Slab<H, T>,
    at: usize,
    items: &[T],
    payer: &Signer,
) -> Result<()> {
    let grown = core::mem::size_of_val(items);
    let space = account.account().data_len().checked_add(grown).ok_or(ProgramError::ArithmeticOverflow)?;
    account.realloc_account(space, *payer.account(), false)?;
    items.iter().try_for_each(|item| account.try_push(*item))?;

    let moved = account.as_mut_slice().get_mut(at..).ok_or(ProgramError::InvalidAccountData)?;
    let kept = moved.len().checked_sub(items.len()).ok_or(ProgramError::InvalidAccountData)?;
    moved.copy_within(..kept, items.len());
    moved.get_mut(..items.len()).ok_or(ProgramError::InvalidAccountData)?.copy_from_slice(items);

    Ok(())
}

/// Takes the `count` items at position `at` out of the tail. The items after them move down, the
/// length drops by `count` whatever spare bytes the account holds, and their rent goes to
/// `recipient`.
pub fn remove<H: SlabSchema + Pod, T: Pod>(
    account: &mut Slab<H, T>,
    at: usize,
    count: usize,
    recipient: AccountView,
) -> Result<()> {
    let kept = account.as_slice().len().checked_sub(count).ok_or(ProgramError::InvalidAccountData)?;
    let moved = account.as_mut_slice().get_mut(at..).filter(|moved| moved.len() >= count);
    moved.ok_or(ProgramError::InvalidAccountData)?.copy_within(count.., 0);
    account.truncate(kept);
    let len = count.checked_mul(core::mem::size_of::<T>()).ok_or(ProgramError::ArithmeticOverflow)?;

    shrink(account, len, recipient)
}

/// Takes `len` bytes off the end of the tail. Their rent goes to `recipient`.
pub fn shrink<H: SlabSchema + Pod, T: Pod>(account: &mut Slab<H, T>, len: usize, recipient: AccountView) -> Result<()> {
    let space = account.account().data_len().checked_sub(len).ok_or(ProgramError::ArithmeticOverflow)?;

    account.realloc_account(space, recipient, false)
}
