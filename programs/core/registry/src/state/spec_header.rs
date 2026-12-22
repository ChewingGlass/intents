//! `SpecHeader<L>`: an account header that `intents_spec` lays out, as the header of an Anchor `Slab`.
//!
//! Anchor checks the owner, the discriminator, and the length of the entries for its own headers.
//! `SpecHeader` keeps those checks and adds the check of the layout in `intents_spec`.

use core::ops::Deref;

use anchor_lang::accounts::{SlabInit, SlabSchema};
use anchor_lang::prelude::*;
use anchor_lang::Owner;
use bytemuck::{Pod, Zeroable};
use intents_spec::SpecError;

use crate::error::RegistryError;

pub trait SpecLayout: Pod {
    const DISCRIMINATOR: &'static [u8];
    const REFUSAL: RegistryError;

    /// Checks the whole account data, discriminator included.
    fn check(data: &[u8]) -> core::result::Result<(), SpecError>;
}

#[repr(transparent)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct SpecHeader<L>(pub(super) L);

impl<L> From<L> for SpecHeader<L> {
    fn from(header: L) -> Self {
        Self(header)
    }
}

impl<L> Deref for SpecHeader<L> {
    type Target = L;

    fn deref(&self) -> &L {
        &self.0
    }
}

impl<L: SpecLayout> Discriminator for SpecHeader<L> {
    const DISCRIMINATOR: &'static [u8] = L::DISCRIMINATOR;
}

impl<L> anchor_lang::IdlAccountType for SpecHeader<L> {}

impl<L: SpecLayout> SlabSchema for SpecHeader<L> {
    const DATA_OFFSET: usize = AnchorHeader::<L>::DATA_OFFSET;
    const MIN_DATA_LEN: usize = AnchorHeader::<L>::MIN_DATA_LEN;

    fn validate(view: &AccountView, data: &[u8]) -> Result<()> {
        AnchorHeader::<L>::validate(view, data)?;

        L::check(data).map_err(|_| L::REFUSAL.into())
    }
}

impl<L: SpecLayout> SlabInit for SpecHeader<L> {
    type Params<'a> = ();

    fn create_and_initialize<'a>(
        payer: &AccountView,
        account: &AccountView,
        space: usize,
        params: &(),
        signer_seeds: Option<&[&[u8]]>,
        payer_signer_seeds: Option<&[&[u8]]>,
    ) -> Result<()> {
        AnchorHeader::<L>::create_and_initialize(payer, account, space, params, signer_seeds, payer_signer_seeds)
    }
}

/// Names the owner and the discriminator of `L`, so it has Anchor's own `SlabSchema` and `SlabInit`.
struct AnchorHeader<L>(L);

impl<L> Owner for AnchorHeader<L> {
    const OWNER: Address = crate::ID;
}

impl<L: SpecLayout> Discriminator for AnchorHeader<L> {
    const DISCRIMINATOR: &'static [u8] = L::DISCRIMINATOR;
}
