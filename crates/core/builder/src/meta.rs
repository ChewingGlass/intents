use intents_spec::builder::PAYER_RENT_PLACEHOLDER;
use intents_spec::AccountRole;
use pinocchio::address::Address;

use crate::address::from_spec;

/// The rent payer in a built instruction. In staged mode the result holds it, and the service puts
/// the intent's rent payer in its place. In executed mode the library writes the rent payer that the
/// caller passes. `Build::instruction` refuses it in a meta that [`Meta::rent_payer`] did not make,
/// such as one copied from a stored message.
pub const RENT_PAYER: Address = from_spec(PAYER_RENT_PLACEHOLDER);

/// An account of a built instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meta {
    address: Address,
    role: AccountRole,
    places_rent_payer: bool,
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
        Self { address: *address, role, places_rent_payer: false }
    }

    /// The rent payer, as a writable signer, in a slot where it funds an account that the
    /// instruction creates. The implementation declares each such slot of a program other than
    /// System and the associated token account program in `funderSlots`, and the registry and the
    /// planner refuse the rent payer in any other slot.
    pub fn rent_payer() -> Self {
        Self { places_rent_payer: true, ..Self::writable_signer(&RENT_PAYER) }
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn role(&self) -> AccountRole {
        self.role
    }

    pub(crate) fn places_rent_payer(&self) -> bool {
        self.places_rent_payer
    }
}
