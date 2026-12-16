//! A wallet's scope and the scope defaults, in the layouts of `intents_spec::registry::scope`. Their size
//! follows the entries, so `Validated` loads them.

use anchor_lang::prelude::*;
use intents_spec::registry::scope::{Scope, ScopeDefaults, SCOPE_DEFAULTS_DISCRIMINATOR, SCOPE_DISCRIMINATOR};

use crate::error::RegistryError;
use crate::state::validated::{Layout, Validated};

pub struct ScopeV1;

pub struct ScopeDefaultsV1;

pub type ScopeAccount = Validated<ScopeV1>;
pub type ScopeDefaultsAccount = Validated<ScopeDefaultsV1>;

impl Discriminator for ScopeV1 {
    const DISCRIMINATOR: &'static [u8] = &SCOPE_DISCRIMINATOR;
}

impl Layout for ScopeV1 {
    fn check(data: &[u8]) -> Result<()> {
        Scope::parse(data).map(drop).map_err(|_| RegistryError::InvalidScope.into())
    }
}

impl Discriminator for ScopeDefaultsV1 {
    const DISCRIMINATOR: &'static [u8] = &SCOPE_DEFAULTS_DISCRIMINATOR;
}

impl Layout for ScopeDefaultsV1 {
    fn check(data: &[u8]) -> Result<()> {
        ScopeDefaults::parse(data).map(drop).map_err(|_| RegistryError::InvalidScope.into())
    }
}

impl Validated<ScopeV1> {
    pub fn authority(&self) -> Result<Address> {
        let data = self.data()?;
        let scope = Scope::parse(&data).map_err(|_| RegistryError::InvalidScope)?;

        Ok(Address::new_from_array(scope.header.authority.0))
    }
}
