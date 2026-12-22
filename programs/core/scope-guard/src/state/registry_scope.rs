//! A scope account of the registry. The guard reads its header only.

use core::ops::Deref;

use anchor_lang::accounts::Slab;
use anchor_lang::prelude::*;
use anchor_lang::Owner;
use bytemuck::{Pod, Zeroable};
use intents_spec::registry::scope::{ScopeEntry, ScopeHeader, SCOPE_DISCRIMINATOR};

use super::REGISTRY;

pub type RegistryScope = Slab<RegistryScopeHeader, ScopeEntry>;

#[repr(transparent)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct RegistryScopeHeader(ScopeHeader);

impl RegistryScopeHeader {
    pub fn is_valid(&self) -> bool {
        self.check().is_ok()
    }

    pub fn authority(&self) -> Address {
        Address::new_from_array(self.0.authority.0)
    }
}

impl Owner for RegistryScopeHeader {
    const OWNER: Address = REGISTRY;
}

impl Discriminator for RegistryScopeHeader {
    const DISCRIMINATOR: &'static [u8] = &SCOPE_DISCRIMINATOR;
}

impl anchor_lang::IdlAccountType for RegistryScopeHeader {}

impl Deref for RegistryScopeHeader {
    type Target = ScopeHeader;

    fn deref(&self) -> &ScopeHeader {
        &self.0
    }
}
