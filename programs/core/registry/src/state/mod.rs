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

use core::marker::PhantomData;

use anchor_lang::accounts::AccountInitialize;
use anchor_lang::prelude::*;
use intents_builder::account::{is_uninitialized, AccountKind, Loaded};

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

/// An account that the Anchor type `A` loads.
pub struct LoadsAs<A>(PhantomData<A>);

impl<A: AnchorAccount> AccountKind for LoadsAs<A> {
    fn matches(account: &AccountView) -> bool {
        A::load(*account).is_ok()
    }
}

/// An `A`, or an address where no program created an account yet.
pub type MaybeCreated<A> = Loaded<Option<LoadsAs<A>>>;

pub(crate) fn created<A: AnchorAccount>(account: &MaybeCreated<A>) -> Result<Option<A>> {
    (!is_uninitialized(account)).then(|| A::load(**account)).transpose()
}

/// The account, created with `space` bytes when no program created it yet. Anchor's
/// `init_if_needed` refuses an existing account whose size differs from `space`.
pub(crate) fn load_or_create<A: AccountInitialize + AnchorAccount>(
    account: &MaybeCreated<A>,
    payer: &Signer,
    space: usize,
    seeds: &[&[u8]],
) -> Result<A> {
    match is_uninitialized(account) {
        true => create(account, payer, space, seeds),
        false => A::load_mut(**account),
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
