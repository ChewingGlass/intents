//! The byte tail of a `Slab<H, u8>`: one document, or lists of more than one type. The helpers are
//! `intents_accounts::stored`, which the scope guard shares. The registry creates its own accounts.

use anchor_lang::accounts::{SlabInit, SlabSchema};
use anchor_lang::prelude::*;
use bytemuck::Pod;

pub use intents_builder::stored::{insert, remove, shrink, tail_offset, TailAccount};

/// Creates `view` with `header` and a tail of `tail_len` zero bytes.
pub(crate) fn create_with_tail<H: SlabInit + SlabSchema + Pod>(
    view: &AccountView,
    payer: &Signer,
    header: H,
    tail_len: usize,
    seeds: &[&[u8]],
) -> Result<TailAccount<H>> {
    intents_builder::stored::create_with_tail(view, payer, header, tail_len, seeds, &crate::ID)
}
