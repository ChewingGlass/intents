//! The accounts that an increase, a decrease and a collect share.

use anchor_lang::prelude::*;
use intents_builder::account::{Loaded, SolPayer};
use intents_builder::token::{Mint, MintOrSol};

use crate::position::PositionV1;

/// The accounts of `orca.whirlpools.liquidity.add`, `remove` and `collect`, in their order. The
/// implementations derive the position account from the position mint.
#[derive(Accounts)]
pub struct ChangePositionV1 {
    pub owner: SolPayer,
    pub position: Loaded<Option<Mint>>,
    pub position_account: Loaded<Option<PositionV1>>,
    pub token_a: Loaded<MintOrSol>,
    pub token_b: Loaded<MintOrSol>,
}
