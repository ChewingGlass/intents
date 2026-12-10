//! The two rounds that every change of an open position starts with. Round 1 reads the position and
//! both mints, and asks for the pool, the owner's position token account, and the owner's accounts of
//! the two mints. Round 2 checks that the pool holds the two mints in order, and that the owner holds
//! the position token.

use pinocchio::account::AccountView;
use pinocchio::address::Address;
use sdp_intents_builder::{Build, BuildError};

use crate::liquidity::{
    check_holds_position, pool_of, position_of, position_token_program, range_array_starts, side, tick_array_address,
    LiquidityAccounts, Side,
};
use crate::position::PositionV1;
use crate::refusal::Stop;
use crate::whirlpool::WhirlpoolHeadV1;

/// The accounts that the implementations of a held position name, in their order.
pub struct HeldAccounts<'v> {
    pub owner: &'v AccountView,
    pub position: &'v AccountView,
    pub position_account: &'v AccountView,
    pub token_a: &'v AccountView,
    pub token_b: &'v AccountView,
}

/// A position that the owner holds, with copies of the position and the pool. The owner's accounts
/// of the two mints are the round's views.
pub struct Held<'a> {
    pub owner: Address,
    pub position: PositionV1,
    pub position_address: Address,
    pub position_token_account: Address,
    pub pool: WhirlpoolHeadV1,
    pub pool_address: Address,
    pub pool_view: &'a AccountView,
    pub a: Side,
    pub b: Side,
    pub account_a: &'a AccountView,
    pub account_b: &'a AccountView,
    pub arrays: [Address; 2],
}

/// The held position, or `None` while the build asks for the round's accounts.
pub fn held_position<'a>(build: &mut Build<'a>, accounts: &HeldAccounts<'_>) -> Result<Option<Held<'a>>, Stop> {
    let owner = *accounts.owner.address();
    let position = *position_of(accounts.position_account, accounts.position.address())?;
    let position_program = position_token_program(accounts.position)?;
    let a = side(build, &owner, accounts.token_a)?;
    let b = side(build, &owner, accounts.token_b)?;
    let position_token_account =
        build.associated_token_address(&owner, accounts.position.address(), &position_program)?;

    let wanted = [position.whirlpool(), position_token_account, a.owner_account, b.owner_account];
    let Some(read_accounts) = build.require_accounts(&wanted)? else {
        return Ok(None);
    };
    let [pool_view, position_token, account_a, account_b] = read_accounts else {
        return Err(BuildError::WrongAccounts.into());
    };

    let pool = *pool_of(pool_view, &a, &b)?;
    check_holds_position(position_token, &owner, accounts.position.address(), &position_program)?;

    let pool_address = position.whirlpool();
    let [lower, upper] = range_array_starts(position.range(), pool.tick_spacing())?;
    let arrays = [tick_array_address(build, &pool_address, lower)?, tick_array_address(build, &pool_address, upper)?];

    Ok(Some(Held {
        owner,
        position,
        position_address: *accounts.position_account.address(),
        position_token_account,
        pool,
        pool_address,
        pool_view,
        a,
        b,
        account_a,
        account_b,
        arrays,
    }))
}

impl Held<'_> {
    pub fn accounts(&self) -> LiquidityAccounts<'_> {
        LiquidityAccounts {
            pool: &self.pool_address,
            head: &self.pool,
            owner: &self.owner,
            position: &self.position_address,
            position_token_account: &self.position_token_account,
            a: &self.a,
            b: &self.b,
            arrays: self.arrays,
        }
    }
}
