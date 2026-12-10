use anchor_lang::prelude::*;

use super::VAULT_SEED;

/// The seeds with which a vault of a bunker signs. The bump is the one that the instruction's
/// `Accounts` struct found for the vault's address.
pub(crate) struct VaultSigner {
    bunker: Address,
    index: [u8; 1],
    bump: [u8; 1],
}

impl VaultSigner {
    pub(crate) fn new(bunker: &Address, index: u8, bump: u8) -> Self {
        Self { bunker: *bunker, index: [index], bump: [bump] }
    }

    pub(crate) fn index(&self) -> u8 {
        let [index] = self.index;

        index
    }

    pub(crate) fn seeds(&self) -> [&[u8]; 4] {
        [VAULT_SEED, self.bunker.as_ref(), &self.index, &self.bump]
    }
}
