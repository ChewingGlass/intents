//! The accounts that a klend reserve deposit and redemption share.

use anchor_lang::prelude::*;

use crate::kamino::KLEND;
use crate::vault::VaultAccounts;

/// The accounts of both implementations, in their order. The implementations name `token_program`
/// and `share_mint` to derive the owner's token accounts. The builder reads both from the reserve.
#[derive(Accounts)]
pub struct BuildReserveV1 {
    #[account(owner = KLEND)]
    pub reserve: UncheckedAccount,
    pub owner: UncheckedAccount,
    pub asset: UncheckedAccount,
    pub token_program: UncheckedAccount,
    pub share_mint: UncheckedAccount,
    pub owner_asset_account: UncheckedAccount,
    pub owner_share_account: UncheckedAccount,
}

impl BuildReserveV1 {
    pub(crate) fn views(&self) -> VaultAccounts<'_> {
        VaultAccounts {
            vault: self.reserve.account(),
            owner: self.owner.address(),
            asset: self.asset.address(),
            owner_asset_account: self.owner_asset_account.account(),
            owner_share_account: self.owner_share_account.account(),
        }
    }
}
