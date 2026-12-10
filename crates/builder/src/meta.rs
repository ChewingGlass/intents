use pinocchio::address::Address;
use sdp_intents_spec::builder::PAYER_RENT_PLACEHOLDER;
use sdp_intents_spec::AccountRole;

/// The rent payer in a built instruction. In staged mode the result holds it, and the service puts
/// the intent's rent payer in its place. In hashed mode the library writes the rent payer that the
/// caller passes. `Build::instruction` refuses it in a meta that [`Meta::rent_payer`] did not make,
/// such as one copied from a stored message.
pub const RENT_PAYER: Address = Address::new_from_array(PAYER_RENT_PLACEHOLDER.0);

/// An account of a built instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meta {
    address: Address,
    role: AccountRole,
    places_rent_payer: bool,
}

impl Meta {
    pub fn readonly(address: &Address) -> Self {
        Self::new(address, false, false)
    }

    pub fn writable(address: &Address) -> Self {
        Self::new(address, false, true)
    }

    pub fn signer(address: &Address) -> Self {
        Self::new(address, true, false)
    }

    pub fn writable_signer(address: &Address) -> Self {
        Self::new(address, true, true)
    }

    /// An account meta from the flags that instruction crates use, such as those of `spl-token-2022`.
    pub fn new(address: &Address, is_signer: bool, is_writable: bool) -> Self {
        Self { address: *address, role: AccountRole::new(is_writable, is_signer), places_rent_payer: false }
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
