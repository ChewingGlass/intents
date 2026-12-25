//! A scope account of the registry, whose layout is checked at load. The guard reads its header only.

use core::ops::Deref;

use anchor_lang::accounts::{Slab, SlabSchema};
use anchor_lang::prelude::*;
use anchor_lang::Owner;
use bytemuck::{Pod, Zeroable};
use intents_spec::registry::scope::{Scope, ScopeEntry, ScopeHeader, SCOPE_DISCRIMINATOR, SCOPE_HEADER_LEN};

use super::REGISTRY;
use crate::error::GuardError;

pub type RegistryScope = Slab<RegistryScopeHeader, ScopeEntry>;

const _: () = assert!(RegistryScope::space_for(0) == SCOPE_HEADER_LEN);

#[repr(transparent)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct RegistryScopeHeader(ScopeHeader);

impl RegistryScopeHeader {
    pub fn authority(&self) -> Address {
        Address::new_from_array(self.0.authority.0)
    }
}

impl SlabSchema for RegistryScopeHeader {
    const DATA_OFFSET: usize = AnchorHeader::DATA_OFFSET;
    const MIN_DATA_LEN: usize = AnchorHeader::MIN_DATA_LEN;

    fn validate(view: &AccountView, data: &[u8]) -> Result<()> {
        AnchorHeader::validate(view, data)?;

        Scope::parse(data).map(drop).map_err(|_| GuardError::BadScope.into())
    }
}

/// Names the owner and the discriminator of a scope, so it has Anchor's own `SlabSchema`.
#[expect(dead_code, reason = "Anchor reads only the size of the header")]
struct AnchorHeader(ScopeHeader);

impl Owner for AnchorHeader {
    const OWNER: Address = REGISTRY;
}

impl Discriminator for AnchorHeader {
    const DISCRIMINATOR: &'static [u8] = &SCOPE_DISCRIMINATOR;
}

impl anchor_lang::IdlAccountType for RegistryScopeHeader {}

impl Deref for RegistryScopeHeader {
    type Target = ScopeHeader;

    fn deref(&self) -> &ScopeHeader {
        &self.0
    }
}
