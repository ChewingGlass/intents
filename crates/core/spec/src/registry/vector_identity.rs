use crate::registry::scope::own_scope_seeds;
use crate::{Address, SpecError};

pub const VECTOR_IDENTITY_TAIL_LEN: usize = 35;
pub const VECTOR_KEY_OFFSET: usize = 112;
pub const VECTOR_VERIFIER_OFFSET: usize = 64;

const OWN_TAG: u8 = 0;
const SHARED_TAG: u8 = 1;

/// The scope that governs a Vector wallet.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum VectorScope {
    /// The scope at the registry PDA of the wallet's system wallet.
    Own,
    /// A scope account that other wallets can name too. The address is not zero.
    Shared(Address),
}

impl VectorScope {
    /// The scope account address. `derive_own` maps the seeds of the own scope to its PDA under the registry.
    pub fn address(
        &self,
        system: &Address,
        derive_own: impl FnOnce(&[&[u8]]) -> Option<Address>,
    ) -> Result<Address, SpecError> {
        match self {
            Self::Own => derive_own(&own_scope_seeds(system)).ok_or(SpecError::BadCode),
            Self::Shared(address) => Ok(*address),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VectorIdentityTail {
    pub scope: VectorScope,
    pub index: u16,
}

impl VectorIdentityTail {
    pub fn parse(bytes: &[u8]) -> Result<Self, SpecError> {
        let [tag, rest @ ..] = bytes else { return Err(SpecError::LengthMismatch) };
        let (address, index) = rest.split_first_chunk::<32>().ok_or(SpecError::LengthMismatch)?;
        let index: [u8; 2] = (*index).try_into().map_err(|_| SpecError::LengthMismatch)?;
        let address = Address(*address);
        let scope = match *tag {
            OWN_TAG if address == Address::default() => VectorScope::Own,
            SHARED_TAG if address != Address::default() => VectorScope::Shared(address),
            _ => return Err(SpecError::BadCode),
        };

        Ok(Self { scope, index: u16::from_le_bytes(index) })
    }

    pub fn bytes(self) -> [u8; VECTOR_IDENTITY_TAIL_LEN] {
        let (tag, address) = match self.scope {
            VectorScope::Own => (OWN_TAG, Address::default()),
            VectorScope::Shared(address) => (SHARED_TAG, address),
        };
        let mut bytes = [0; VECTOR_IDENTITY_TAIL_LEN];
        let (tag_byte, rest) = bytes.split_at_mut(1);
        let (address_bytes, index) = rest.split_at_mut(32);
        tag_byte.copy_from_slice(&[tag]);
        address_bytes.copy_from_slice(&address.0);
        index.copy_from_slice(&self.index.to_le_bytes());

        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tail(tag: u8, address: [u8; 32]) -> [u8; VECTOR_IDENTITY_TAIL_LEN] {
        let mut bytes = [0; VECTOR_IDENTITY_TAIL_LEN];
        bytes[0] = tag;
        bytes[1..33].copy_from_slice(&address);

        bytes
    }

    #[test]
    fn a_shared_tail_round_trips_with_a_little_endian_index() {
        let shared = VectorIdentityTail { scope: VectorScope::Shared(Address([11; 32])), index: 0x0201 };
        let bytes = shared.bytes();
        assert_eq!(bytes.first(), Some(&1));
        assert_eq!(bytes.get(1..33), Some(&[11; 32][..]));
        assert_eq!(bytes.get(33..), Some(&[1, 2][..]));
        assert_eq!(VectorIdentityTail::parse(&bytes), Ok(shared));
    }

    #[test]
    fn an_own_tail_round_trips_with_zero_address_bytes() {
        let own = VectorIdentityTail { scope: VectorScope::Own, index: u16::MAX };
        let bytes = own.bytes();
        assert_eq!(bytes.get(..33), Some(&[0; 33][..]));
        assert_eq!(VectorIdentityTail::parse(&bytes), Ok(own));
    }

    #[test]
    fn the_parser_refuses_every_other_form() {
        assert_eq!(VectorIdentityTail::parse(&tail(0, [1; 32])), Err(SpecError::BadCode));
        assert_eq!(VectorIdentityTail::parse(&tail(1, [0; 32])), Err(SpecError::BadCode));
        assert_eq!(VectorIdentityTail::parse(&tail(2, [1; 32])), Err(SpecError::BadCode));
        assert_eq!(VectorIdentityTail::parse(&tail(255, [0; 32])), Err(SpecError::BadCode));
        assert_eq!(VectorIdentityTail::parse(&[0; 34]), Err(SpecError::LengthMismatch));
        assert_eq!(VectorIdentityTail::parse(&[0; 36]), Err(SpecError::LengthMismatch));
        assert_eq!(VectorIdentityTail::parse(&[]), Err(SpecError::LengthMismatch));
    }

    #[test]
    fn the_own_scope_derives_from_the_system_wallet_and_the_shared_scope_is_its_address() {
        let system = Address([7; 32]);
        let derived = Address([9; 32]);
        let own = VectorScope::Own.address(&system, |seeds| {
            assert_eq!(seeds, &[b"scope".as_slice(), &[7; 32]]);
            Some(derived)
        });
        assert_eq!(own, Ok(derived));
        assert_eq!(VectorScope::Own.address(&system, |_| None), Err(SpecError::BadCode));
        assert_eq!(VectorScope::Shared(Address([3; 32])).address(&system, |_| None), Ok(Address([3; 32])));
    }
}
