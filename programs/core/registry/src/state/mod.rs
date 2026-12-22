//! The accounts of the registry. Each one starts with its 8-byte Anchor discriminator.
//!
//! An account of a fixed size is an `Account<T>`. An account with a list or a document is a
//! `Slab<H, T>`, which checks the owner, the discriminator, and the length before it returns.

pub mod buffer;
pub mod builder_deployment;
pub mod config;
pub mod fresh;
pub mod index;
pub mod labels;
pub mod organization;
pub mod scope;
pub mod scope_change;
pub mod scratch;
pub mod spec_header;
pub mod tail;
pub mod validated;
pub mod version;
pub mod wire;

use anchor_lang::accounts::AccountInitialize;
use anchor_lang::prelude::*;

use crate::error::RegistryError;
use wire::SemverV1;
pub use wire::{semver, stored_version};

pub use intents_spec::registry::{BUFFER_SEED, CONFIG_SEED, INDEX_SEED, ORGANIZATION_SEED};

/// SHA-256 through the syscall, which binds a document's name to its id's name hash.
pub(crate) struct ProgramHasher;

impl intents_spec::NameHasher for ProgramHasher {
    fn sha256(bytes: &[u8]) -> [u8; 32] {
        anchor_lang::sha256(bytes)
    }
}

/// Whether no account exists at the address of `view`.
pub(crate) fn absent(view: &AccountView) -> bool {
    // allow-account-check: Anchor has no type for an address that may hold no account
    view.data_len() == 0 && view.owned_by(&System::id())
}

/// The account of `view`, created with `space` bytes when it is absent. Anchor's `init_if_needed`
/// refuses an existing account whose size differs from `space`.
pub(crate) fn load_or_create<A: AccountInitialize + AnchorAccount>(
    view: &AccountView,
    payer: &Signer,
    space: usize,
    seeds: &[&[u8]],
) -> Result<A> {
    match absent(view) {
        true => create(view, payer, space, seeds),
        false => A::load_mut(*view),
    }
}

fn create<A: AccountInitialize>(view: &AccountView, payer: &Signer, space: usize, seeds: &[&[u8]]) -> Result<A> {
    A::create_and_initialize(payer.account(), view, space, &crate::ID, &Default::default(), Some(seeds), None)
}

/// Moves every lamport of a registry account to `recipient`, then closes it.
pub(crate) fn close(view: &mut AccountView, recipient: &mut AccountView) -> Result<()> {
    require!(view.address() != recipient.address(), RegistryError::WrongAccount);

    // allow-account-check: the handler closes an account that its accounts struct holds unchecked
    let lamports = recipient.lamports().checked_add(view.lamports()).ok_or(ProgramError::ArithmeticOverflow)?;
    recipient.set_lamports(lamports);
    view.set_lamports(0);

    view.close()
}

/// Casts to spec's `SemverV1`, because the IDL build stores a copy of it without an order.
pub fn compare_versions(a: &SemverV1, b: &SemverV1) -> core::cmp::Ordering {
    let spec = |version: &SemverV1| bytemuck::cast::<SemverV1, intents_spec::wire::SemverV1>(*version);

    spec(a).cmp(&spec(b))
}

pub fn spec_address(address: &Address) -> intents_spec::Address {
    intents_spec::Address(address.to_bytes())
}
