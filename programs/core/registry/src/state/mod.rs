//! The accounts of the registry. Each one starts with its 8-byte Anchor discriminator.
//!
//! An account of a fixed size is an `Account<T>`. An account with a list or a document is a
//! `Slab<H, T>`, which checks the owner, the discriminator, and the length before it returns.

pub mod buffer;
pub mod builder_deployment;
pub mod config;
pub mod index;
pub mod labels;
pub mod organization;
pub mod scope;
pub mod scope_change;
pub mod spec_header;
pub mod tail;
pub mod version;
pub mod wire;

use core::ops::Deref;

use anchor_lang::accounts::AccountInitialize;
use anchor_lang::prelude::*;
use intents_builder::account::is_uninitialized;

use wire::SemverV1;
pub use wire::{semver, stored_version};

pub(crate) use intents_builder::ProgramHasher;

pub use intents_spec::registry::{BUFFER_SEED, CONFIG_SEED, INDEX_SEED, ORGANIZATION_SEED};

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
    /// The account, created with `space` bytes when no program created it yet. Anchor's
    /// `init_if_needed` refuses an existing account whose size differs from `space`.
    pub(crate) fn get_or_create(&mut self, payer: &Signer, space: usize, seeds: &[&[u8]]) -> Result<&mut A> {
        if let Self::Missing(view) = self {
            *self = Self::Existing(create(view, payer, space, seeds)?);
        }

        match self {
            Self::Existing(account) => Ok(account),
            Self::Missing(_) => Err(ProgramError::UninitializedAccount),
        }
    }
}

fn create<A: AccountInitialize>(view: &AccountView, payer: &Signer, space: usize, seeds: &[&[u8]]) -> Result<A> {
    A::create_and_initialize(payer.account(), view, space, &crate::ID, &Default::default(), Some(seeds), None)
}

/// Casts to spec's `SemverV1`, because the IDL build stores a copy of it without an order.
pub fn compare_versions(a: &SemverV1, b: &SemverV1) -> core::cmp::Ordering {
    let spec = |version: &SemverV1| bytemuck::cast::<SemverV1, intents_spec::wire::SemverV1>(*version);

    spec(a).cmp(&spec(b))
}

pub fn spec_address(address: &Address) -> intents_spec::Address {
    intents_spec::Address(address.to_bytes())
}

/// [`spec_address`] in place: both types are 32 bytes with an alignment of one.
pub fn spec_address_ref(address: &Address) -> &intents_spec::Address {
    bytemuck::cast_ref(address.as_array())
}
