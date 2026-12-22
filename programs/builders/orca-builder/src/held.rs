//! The two rounds that every change of an open position starts with. Round 1 reads the position and
//! both mints, and asks for the pool, the owner's position token account, and the owner's accounts of
//! the two mints. Round 2 checks that the pool holds the two mints in order, and that the owner holds
//! the position token.

use intents_builder::account::read;
use intents_builder::{Build, BuildError};
use pinocchio::account::AccountView;
use pinocchio::address::Address;

use crate::instructions::ChangePositionV1;
use crate::liquidity::{
    check_holds_position, check_mints, open_receiving_side, position_of, position_token_program, range_array_starts,
    side, tick_array_address, LiquidityAccounts, Side,
};
use crate::position::PositionV1;
use crate::refusal::{Refusal, Stop};
use crate::whirlpool::WhirlpoolHeadV1;

/// A position that the owner holds, with copies of the position and the pool. The owner's accounts
/// of the two mints are the round's views.
pub struct Held<'a> {
    pub owner: Address,
    pub owner_lamports: u64,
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

pub fn held_position<'a>(build: &mut Build<'a>, accounts: &ChangePositionV1) -> Result<Held<'a>, Stop> {
    let owner = *accounts.owner.address();
    let position = *position_of(&accounts.position_account, accounts.position.address())?;
    let position_program = position_token_program(&accounts.position)?;
    let a = side(build, &owner, &accounts.token_a)?;
    let b = side(build, &owner, &accounts.token_b)?;
    let position_token_account =
        build.associated_token_address(&owner, accounts.position.address(), &position_program)?;

    let wanted = [position.whirlpool(), position_token_account, a.owner_account, b.owner_account];
    let read_accounts = build.require_accounts(&wanted)?;
    let [pool_view, position_token, account_a, account_b] = read_accounts else {
        return Err(BuildError::WrongAccounts.into());
    };

    let pool = *read::<WhirlpoolHeadV1>(pool_view).ok_or(Refusal::NotAWhirlpool)?;
    check_mints(&pool, &a, &b)?;
    check_holds_position(position_token, &owner, accounts.position.address(), &position_program)?;

    let pool_address = position.whirlpool();
    let [lower, upper] = range_array_starts(position.range(), pool.tick_spacing())?;
    let arrays = [tick_array_address(build, &pool_address, lower)?, tick_array_address(build, &pool_address, upper)?];

    Ok(Held {
        owner,
        owner_lamports: accounts.owner.sol_balance(),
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
    })
}

impl Held<'_> {
    pub fn open_receiving_sides(&self, build: &mut Build<'_>) -> Result<(), Stop> {
        [(&self.a, self.account_a), (&self.b, self.account_b)]
            .into_iter()
            .try_for_each(|(side, account)| open_receiving_side(build, side, &self.owner, account, self.owner_lamports))
    }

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
