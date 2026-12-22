//! The accounts that an increase, a decrease and a collect share.

use anchor_lang::prelude::*;
use intents_builder::account::{Loaded, SolPayer};
use intents_builder::token::NamedMint;

use crate::position::PositionV1;

/// The accounts of `orca.whirlpools.liquidity.add`, `remove` and `collect`, in their order. The
/// implementations derive the position account from the position mint.
#[derive(Accounts)]
pub struct ChangePositionV1 {
    pub owner: Loaded<SolPayer>,
    pub position: Loaded<NamedMint>,
    pub position_account: Loaded<Option<PositionV1>>,
    pub token_a: Loaded<NamedMint>,
    pub token_b: Loaded<NamedMint>,
}
