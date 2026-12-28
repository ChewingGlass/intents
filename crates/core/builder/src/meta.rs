use intents_spec::builder::PAYER_RENT_PLACEHOLDER;
use intents_spec::AccountRole;
use pinocchio::address::Address;

use crate::address::from_spec;

/// The rent payer in a built instruction. In staged mode the result holds it, and the service puts
/// the intent's rent payer in its place. In executed mode the library writes the rent payer that the
/// caller passes.
pub const RENT_PAYER: Address = from_spec(PAYER_RENT_PLACEHOLDER);

/// An account of a built instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meta {
    address: Address,
    role: AccountRole,
}

impl Meta {
    pub fn readonly(address: &Address) -> Self {
        Self::with_role(address, AccountRole::Readonly)
    }

    pub fn writable(address: &Address) -> Self {
        Self::with_role(address, AccountRole::Writable)
    }

    pub fn signer(address: &Address) -> Self {
        Self::with_role(address, AccountRole::ReadonlySigner)
    }

    pub fn writable_signer(address: &Address) -> Self {
        Self::with_role(address, AccountRole::WritableSigner)
    }

    pub fn with_role(address: &Address, role: AccountRole) -> Self {
        Self { address: *address, role }
    }

    /// The rent payer, as a writable signer. It may stand at any account. The guards keep its tokens
    /// and its authorities, and the rent cap bounds what it spends.
    pub fn rent_payer() -> Self {
        Self::writable_signer(&RENT_PAYER)
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn role(&self) -> AccountRole {
        self.role
    }
}
