use crate::wire::code::wire_code;

wire_code! {
    /// The numeric `AccountRole` of an account in an instruction.
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
    pub enum AccountRole {
        Readonly = 0,
        Writable = 1,
        ReadonlySigner = 2,
        WritableSigner = 3,
    }
}

impl AccountRole {
    pub fn new(writable: bool, signer: bool) -> Self {
        match (writable, signer) {
            (false, false) => Self::Readonly,
            (true, false) => Self::Writable,
            (false, true) => Self::ReadonlySigner,
            (true, true) => Self::WritableSigner,
        }
    }

    pub fn writable(self) -> bool {
        matches!(self, Self::Writable | Self::WritableSigner)
    }

    pub fn signer(self) -> bool {
        matches!(self, Self::ReadonlySigner | Self::WritableSigner)
    }

    /// The role that grants each flag that either role grants.
    pub fn union(self, other: Self) -> Self {
        Self::new(self.writable() || other.writable(), self.signer() || other.signer())
    }

    /// The role with the signer role added when `signs` holds.
    pub fn signed_if(self, signs: bool) -> Self {
        Self::new(self.writable(), self.signer() || signs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_is_its_two_flags() {
        assert_eq!(u8::from(AccountRole::new(true, true)), 3);
        assert_eq!(u8::from(AccountRole::new(false, true)), 2);
        assert!(AccountRole::Writable.writable() && !AccountRole::Writable.signer());
        assert_eq!(AccountRole::Writable.union(AccountRole::ReadonlySigner), AccountRole::WritableSigner);
    }

    #[test]
    fn a_signing_address_only_adds_the_signer_role() {
        assert_eq!(AccountRole::Writable.signed_if(true), AccountRole::WritableSigner);
        assert_eq!(AccountRole::Readonly.signed_if(true), AccountRole::ReadonlySigner);
        assert_eq!(AccountRole::WritableSigner.signed_if(false), AccountRole::WritableSigner);
        assert_eq!(AccountRole::Writable.signed_if(false), AccountRole::Writable);
    }
}
