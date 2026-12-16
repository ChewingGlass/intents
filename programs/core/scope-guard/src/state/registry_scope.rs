//! A scope account of the registry, checked at load. The guard reads its header only.

use core::ops::Deref;

use anchor_lang::prelude::*;
use intents_spec::registry::scope::{Scope, ScopeHeader};
use intents_spec::REGISTRY_PROGRAM;

const REGISTRY: Address = Address::new_from_array(REGISTRY_PROGRAM.0);

pub struct RegistryScope {
    view: AccountView,
}

impl RegistryScope {
    pub fn header(&self) -> Result<ScopeHeader> {
        Ok(*parse(&self.view.try_borrow()?)?.header)
    }

    pub fn authority(&self) -> Result<Address> {
        Ok(Address::new_from_array(self.header()?.authority.0))
    }
}

fn parse(data: &[u8]) -> Result<Scope<'_>> {
    Scope::parse(data).map_err(|_| ProgramError::InvalidAccountData)
}

impl AnchorAccount for RegistryScope {
    type Data = AccountView;

    fn load(view: AccountView) -> Result<Self> {
        require!(view.owned_by(&REGISTRY), ProgramError::InvalidAccountOwner);
        parse(&view.try_borrow()?)?;

        Ok(Self { view })
    }

    fn account(&self) -> &AccountView {
        &self.view
    }
}

impl Deref for RegistryScope {
    type Target = AccountView;

    fn deref(&self) -> &AccountView {
        &self.view
    }
}

impl AsRef<AccountView> for RegistryScope {
    fn as_ref(&self) -> &AccountView {
        &self.view
    }
}

impl AsRef<Address> for RegistryScope {
    fn as_ref(&self) -> &Address {
        self.view.address()
    }
}

impl anchor_lang::IdlAccountType for RegistryScope {}
