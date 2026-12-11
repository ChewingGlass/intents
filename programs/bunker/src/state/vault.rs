use anchor_lang::prelude::*;

use super::VAULT_SEED;
use crate::owner_signature::OwnerApproved;

/// A vault of a bunker, at the address that the instruction's `Accounts` struct derived with
/// `bump`. It cannot sign until the owner's signature verifies ([`Self::approve`]).
pub(crate) struct VaultSigner {
    address: Address,
    bunker: Address,
    index: [u8; 1],
    bump: [u8; 1],
}

impl VaultSigner {
    pub(crate) fn new(address: &Address, bunker: &Address, index: u8, bump: u8) -> Self {
        Self { address: *address, bunker: *bunker, index: [index], bump: [bump] }
    }

    pub(crate) fn address(&self) -> &Address {
        &self.address
    }

    pub(crate) fn index(&self) -> u8 {
        let [index] = self.index;

        index
    }

    /// Takes the owner's approval, which only a verified signature makes.
    pub(crate) fn approve(self, _approved: OwnerApproved) -> ApprovedVault {
        ApprovedVault { vault: self }
    }
}

/// A vault whose owner signed the text of this execution. Its [`Self::signer_seeds`] are the only
/// seeds with which the bunker signs as a vault (`tests/vault_signing.rs`).
pub(crate) struct ApprovedVault {
    vault: VaultSigner,
}

impl ApprovedVault {
    pub(crate) fn signer_seeds(&self) -> [&[u8]; 4] {
        [VAULT_SEED, self.vault.bunker.as_ref(), &self.vault.index, &self.vault.bump]
    }
}
