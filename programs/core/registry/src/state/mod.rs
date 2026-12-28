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

use anchor_lang::prelude::*;

use wire::SemverV1;
pub use wire::{semver, stored_version};

pub(crate) use intents_builder::ProgramHasher;

pub use intents_spec::registry::{BUFFER_SEED, CONFIG_SEED, INDEX_SEED, ORGANIZATION_SEED};

pub use intents_builder::stored::MaybeCreated;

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
