//! A builder holds two address types: `pinocchio::address::Address` for the accounts and the
//! instructions, and `intents_spec::Address` for the spec and the engine. Both hold the same 32 bytes.

use pinocchio::address::Address;

pub const fn to_spec(address: &Address) -> intents_spec::Address {
    intents_spec::Address(address.to_bytes())
}

pub const fn from_spec(address: intents_spec::Address) -> Address {
    Address::new_from_array(address.0)
}
