//! The byte tail of a `Slab<H, u8>`: one document, or lists of more than one type.

use anchor_lang::accounts::{Slab, SlabInit, SlabSchema};
use anchor_lang::prelude::*;
use anchor_lang::AccountRealloc;
use bytemuck::Pod;
use intents_builder::account::AddressOnly;

use crate::error::RegistryError;

pub type TailAccount<H> = Slab<H, u8>;

/// The bytes before the tail.
pub const fn tail_offset<H: SlabSchema + Pod>() -> usize {
    TailAccount::<H>::space_for(0)
}

/// Creates `view` with `header` and a tail of `tail_len` zero bytes. Anchor sets the length of a
/// tail only one item at a time, which costs too much for a document, so this writes the length.
pub(crate) fn create_with_tail<H: SlabInit + SlabSchema + Pod>(
    view: &AccountView,
    payer: &Signer,
    header: H,
    tail_len: usize,
    seeds: &[&[u8]],
) -> Result<TailAccount<H>> {
    let tail_len = u32::try_from(tail_len).map_err(|_| ProgramError::ArithmeticOverflow)?;
    let space = TailAccount::<H>::try_space_for(tail_len)?;
    *super::create::<TailAccount<H>>(view, payer, space, seeds)? = header;

    let mut created = *view;
    #[allow(clippy::disallowed_methods, reason = "`Slab` sets the length of a tail only one item at a time")]
    created
        .try_borrow_mut()?
        .get_mut(..tail_offset::<H>())
        .and_then(<[u8]>::last_chunk_mut)
        .map(|len| *len = tail_len.to_le_bytes())
        .ok_or(RegistryError::WrongAccount)?;

    TailAccount::load_mut(*view)
}

/// Inserts `bytes` at `offset` of the tail. `payer` funds the bytes that the account grows by.
pub(crate) fn insert<H: SlabSchema + Pod>(
    account: &mut TailAccount<H>,
    offset: usize,
    bytes: &[u8],
    payer: &Signer,
) -> Result<()> {
    let space = account.account().data_len().checked_add(bytes.len()).ok_or(ProgramError::ArithmeticOverflow)?;
    account.realloc_account(space, *payer.account(), false)?;
    bytes.iter().try_for_each(|byte| account.try_push(*byte))?;

    let moved = account.as_mut_slice().get_mut(offset..).ok_or(RegistryError::WrongAccount)?;
    moved.rotate_right(bytes.len());

    Ok(())
}

/// Takes `len` bytes off the end of the tail. Their rent goes to `recipient`.
pub(crate) fn shrink<H: SlabSchema + Pod>(
    account: &mut TailAccount<H>,
    len: usize,
    recipient: &AddressOnly,
) -> Result<()> {
    let space = account.account().data_len().checked_sub(len).ok_or(ProgramError::ArithmeticOverflow)?;

    account.realloc_account(space, *recipient.account(), false)
}
