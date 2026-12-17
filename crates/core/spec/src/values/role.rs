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

    /// Whether an entry that the approved instruction builds with this role may run with `running`.
    /// An entry of an address that signs the intent may add the signer role. No entry may add the
    /// writable role or drop a role.
    pub fn admits(self, running: Self, signs_intent: bool) -> bool {
        running == self || running == self.signed_if(signs_intent)
    }
}

#[cfg(kani)]
mod proofs {
    use super::AccountRole;
    use crate::Address;

    fn any_role() -> AccountRole {
        AccountRole::new(kani::any(), kani::any())
    }

    /// For any address and a signing set of one or two addresses, an admitted role keeps the
    /// writable role, keeps each signer role, and adds the signer role only for an address in the set.
    #[kani::proof]
    #[kani::unwind(34)]
    fn a_running_role_only_adds_the_signer_role_of_a_signing_address() {
        let [first, second] = [Address(kani::any()), Address(kani::any())];
        let two: bool = kani::any();
        let address = Address(kani::any());
        let signs = address == first || (two && address == second);
        let (approved, running) = (any_role(), any_role());

        if approved.admits(running, signs) {
            assert!(running.writable() == approved.writable());
            assert!(running.signer() || !approved.signer());
            assert!(running == approved || signs);
        }

        assert!(approved.admits(approved.signed_if(signs), signs));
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
        assert!(AccountRole::Readonly.admits(AccountRole::ReadonlySigner, true));
        assert!(AccountRole::Writable.admits(AccountRole::WritableSigner, true));
        assert!(AccountRole::Readonly.admits(AccountRole::Readonly, true));
        assert!(!AccountRole::ReadonlySigner.admits(AccountRole::Readonly, true));
        assert!(!AccountRole::WritableSigner.admits(AccountRole::Writable, true));
        assert!(!AccountRole::Readonly.admits(AccountRole::ReadonlySigner, false));
        assert!(!AccountRole::Readonly.admits(AccountRole::WritableSigner, true));
    }
}
