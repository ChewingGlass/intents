//! The accounts that a deposit and a withdrawal share.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::token::TokenAccount;

use crate::vault::VaultV1;

/// The accounts of both implementations, in their order. The implementations name `token_program` and `share_mint`
/// to derive the owner's token accounts. The builder reads both from the vault.
#[derive(Accounts)]
pub struct BuildVaultV1 {
    pub vault: Loaded<VaultV1>,
    pub owner: AddressOnly,
    pub asset: AddressOnly,
    pub token_program: AddressOnly,
    pub share_mint: AddressOnly,
    pub owner_asset_account: Loaded<Option<TokenAccount<'static>>>,
    pub owner_share_account: Loaded<Option<TokenAccount<'static>>>,
}
