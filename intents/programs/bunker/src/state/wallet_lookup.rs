use anchor_lang::prelude::*;

pub const WALLET_LOOKUP_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_WALLET_LOOKUP_SEED;
pub const WALLET_LOOKUP_VERSION: u8 = 1;

/// The bunker and the index of the vault that derives this account. Neither changes, so off-chain
/// readers find a vault's bunker here and read the owner from the bunker.
#[account]
#[repr(C)]
pub struct WalletLookupV1 {
    pub version: u8,
    pub bunker: Address,
    pub vault_index: u8,
    pub bump: u8,
    pub reserved: [u8; 5],
}

impl WalletLookupV1 {
    pub fn of_vault(bunker: Address, vault_index: u8, bump: u8) -> Self {
        Self { version: WALLET_LOOKUP_VERSION, bunker, vault_index, bump, reserved: [0; 5] }
    }
}

const _: () = {
    assert!(core::mem::size_of::<WalletLookupV1>() == 40);
    assert!(core::mem::align_of::<WalletLookupV1>() == 1);
    assert!(core::mem::offset_of!(WalletLookupV1, version) == 0);
    assert!(core::mem::offset_of!(WalletLookupV1, bunker) == 1);
    assert!(core::mem::offset_of!(WalletLookupV1, vault_index) == 33);
    assert!(core::mem::offset_of!(WalletLookupV1, bump) == 34);
    assert!(core::mem::offset_of!(WalletLookupV1, reserved) == 35);
    assert!(core::mem::size_of::<WalletLookupV1>() == sdp_intents_bunker_text::WALLET_LOOKUP_LEN - 8);
};
