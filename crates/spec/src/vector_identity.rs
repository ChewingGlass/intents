use crate::cluster::Cluster;
use crate::{Address, SpecError};

pub const VECTOR_IDENTITY_TAIL_LEN: usize = 34;
pub const VECTOR_KEY_OFFSET: usize = 112;
pub const VECTOR_VERIFIER_OFFSET: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VectorIdentityTail {
    pub scope: Option<Address>,
    pub index: u16,
}

impl VectorIdentityTail {
    pub fn parse(bytes: &[u8]) -> Result<Self, SpecError> {
        let (scope, index) = bytes.split_first_chunk().ok_or(SpecError::LengthMismatch)?;
        let index = index.try_into().map_err(|_| SpecError::LengthMismatch)?;

        Ok(Self { scope: (*scope != [0; 32]).then_some(Address(*scope)), index: u16::from_le_bytes(index) })
    }

    /// The scope that governs the wallet: its own, or the cluster's default scope for zero scope bytes.
    pub fn effective_scope(&self, cluster: Cluster) -> Address {
        self.scope.unwrap_or(cluster.default_scope())
    }

    pub fn bytes(self) -> [u8; VECTOR_IDENTITY_TAIL_LEN] {
        let mut bytes = [0; VECTOR_IDENTITY_TAIL_LEN];
        let (scope, index) = bytes.split_at_mut(32);
        scope.copy_from_slice(&self.scope.unwrap_or_default().0);
        index.copy_from_slice(&self.index.to_le_bytes());

        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_is_little_endian() {
        let scoped = VectorIdentityTail { scope: Some(Address([11; 32])), index: 0x0201 };
        let bytes = scoped.bytes();
        assert_eq!(bytes.get(..32), Some(&[11; 32][..]));
        assert_eq!(bytes.get(32..), Some(&[1, 2][..]));
        assert_eq!(VectorIdentityTail::parse(&bytes), Ok(scoped));

        let unscoped = VectorIdentityTail { scope: None, index: u16::MAX };
        assert_eq!(VectorIdentityTail::parse(&unscoped.bytes()), Ok(unscoped));
        assert_eq!(unscoped.effective_scope(Cluster::Devnet), Cluster::Devnet.default_scope());
        assert_eq!(scoped.effective_scope(Cluster::Devnet), Address([11; 32]));
        assert_eq!(VectorIdentityTail::parse(&[0; 32]), Err(SpecError::LengthMismatch));
    }
}
