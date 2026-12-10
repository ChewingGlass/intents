//! A text prints the labels of the vault's own book, so a change to the book changes what an unused
//! text means. After `alice` moves to a new address, a text that sent to `alice` renders again for a
//! send to the new address. So a span that changes the book moves every lane (`DESIGN.md`, 4.7).
//! The rule follows the book's bytes, not an interface, so every instruction that writes the book
//! moves the lanes.

use anchor_lang::prelude::*;
use sdp_intents_inner_intent::REGISTRY;
use sdp_intents_spec::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};

/// The vault's own book before a span runs.
pub(crate) enum BookBeforeSpan {
    /// The book is not among the span's accounts, or it is readonly there. A program writes an
    /// account only when its caller passes it as writable, so the span cannot change it.
    Unwritable,
    Writable {
        book: AccountView,
        digest: [u8; 32],
    },
}

impl BookBeforeSpan {
    /// Reads the book of `vault` among `accounts`. Every call of the span takes its accounts from
    /// `accounts`, so the bunker reads it before the first call.
    pub(crate) fn read(vault: &Address, accounts: &[AccountView]) -> Result<Self> {
        let (address, _) =
            anchor_lang::find_program_address(&[LABELS_SEED, vault.as_ref(), &OWN_BOOK_NAME_HASH], &REGISTRY);
        let writable = accounts.iter().find(|account| account.address() == &address && account.is_writable());

        Ok(match writable {
            Some(book) => Self::Writable { book: *book, digest: digest(book)? },
            None => Self::Unwritable,
        })
    }

    pub(crate) fn changed(&self) -> Result<bool> {
        match self {
            Self::Unwritable => Ok(false),
            Self::Writable { book, digest: before } => Ok(digest(book)? != *before),
        }
    }
}

fn digest(book: &AccountView) -> Result<[u8; 32]> {
    let data = book.try_borrow()?;

    Ok(solana_sha256_hasher::hash(&data).to_bytes())
}
