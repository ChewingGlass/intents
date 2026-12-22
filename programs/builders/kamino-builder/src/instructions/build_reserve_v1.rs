//! The accounts that a klend reserve deposit and redemption share.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded, SolPayer};
use intents_builder::token::TokenAccount;

use crate::reserve::ReserveV1;

/// The accounts of both implementations, in their order. The implementations name `token_program`
/// and `share_mint` to derive the owner's token accounts. The builder reads both from the reserve.
#[derive(Accounts)]
pub struct BuildReserveV1 {
    pub reserve: Loaded<ReserveV1>,
    pub owner: Loaded<SolPayer>,
    pub asset: AddressOnly,
    pub token_program: AddressOnly,
    pub share_mint: AddressOnly,
    pub owner_asset_account: Loaded<Option<TokenAccount<'static>>>,
    pub owner_share_account: Loaded<Option<TokenAccount<'static>>>,
}
