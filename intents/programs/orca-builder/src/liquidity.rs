//! What the liquidity builders share: the two token sides of a pool, the position that a mint names,
//! and the Whirlpool instructions that change a position.
//!
//! The System program as a mint is SOL, which the pool holds as wrapped SOL. A side of SOL moves
//! through the owner's temporary wrapped SOL account (`sdp_intents_builder::wrapped_sol`), so the
//! owner's lamports pay in and receive. A side of a token moves through the owner's associated token
//! account.

use alloc::string::ToString;
use alloc::vec::Vec;

use pinocchio::account::AccountView;
use pinocchio::address::Address;
use sdp_intents_builder::account::read;
use sdp_intents_builder::account::Slot;
use sdp_intents_builder::programs::{MEMO, SYSTEM, TOKEN, TOKEN_2022};
use sdp_intents_builder::token::{token_account_amount, token_slot};
use sdp_intents_builder::wrapped_sol::{WrappedSol, WRAPPED_SOL};
use sdp_intents_builder::{Build, BuildError, Meta};
use sdp_intents_orca_ticks::array_start;

use crate::position::PositionV1;
use crate::price::TickRange;
use crate::refusal::{Refusal, Stop};
use crate::whirlpool::WhirlpoolHeadV1;
use crate::WHIRLPOOL_PROGRAM;

/// `sha256("global:<instruction>")[..8]` of each Whirlpool instruction that the builders name.
pub const OPEN_POSITION_WITH_TOKEN_EXTENSIONS: [u8; 8] = [212, 47, 95, 92, 114, 102, 131, 250];
pub const INITIALIZE_DYNAMIC_TICK_ARRAY: [u8; 8] = [41, 33, 165, 200, 120, 231, 142, 50];
use sdp_intents_spec::whirlpool::INCREASE_LIQUIDITY_BY_TOKEN_AMOUNTS_V2;
pub const DECREASE_LIQUIDITY_V2: [u8; 8] = [58, 127, 188, 62, 79, 82, 196, 96];
pub const UPDATE_FEES_AND_REWARDS: [u8; 8] = [154, 230, 250, 13, 236, 209, 75, 223];
pub const COLLECT_FEES_V2: [u8; 8] = [207, 117, 95, 191, 229, 180, 226, 15];
pub const CLOSE_POSITION: [u8; 8] = [123, 134, 81, 0, 49, 68, 98, 98];
pub const CLOSE_POSITION_WITH_TOKEN_EXTENSIONS: [u8; 8] = [1, 182, 135, 59, 155, 25, 99, 223];

/// The borsh `None` of `remaining_accounts_info`: no transfer hook and no supplemental array.
const NO_REMAINING_ACCOUNTS: u8 = 0;

/// The byte of a Token-2022 account that names its type, after the 165 bytes of a token account.
const ACCOUNT_TYPE: usize = 165;
const ACCOUNT_TYPE_MINT: u8 = 1;
const MINT_LEN: usize = 82;
const MINT_DECIMALS: usize = 44;
const NATIVE_DECIMALS: u8 = 9;

/// One token of a pool as the owner holds it.
pub struct Side {
    /// The mint that the pool holds: wrapped SOL for SOL.
    pub mint: Address,
    pub token_program: Address,
    pub decimals: u8,
    /// The owner's temporary wrapped SOL account for SOL, or its associated token account.
    pub owner_account: Address,
    pub wrapped: Option<WrappedSol>,
}

/// `mint` as a side of the owner. A mint of neither token program is refused.
pub fn side(build: &mut Build<'_>, owner: &Address, mint: &AccountView) -> Result<Side, Stop> {
    if *mint.address() == SYSTEM {
        let wrapped = WrappedSol::of(owner)?;

        return Ok(Side {
            mint: WRAPPED_SOL,
            token_program: TOKEN,
            decimals: NATIVE_DECIMALS,
            owner_account: *wrapped.address(),
            wrapped: Some(wrapped),
        });
    }

    let token_program = [TOKEN, TOKEN_2022]
        .into_iter()
        .find(|program| mint.owned_by(program))
        .ok_or(Refusal::UnsupportedTokenProgram)?;
    let decimals = mint_decimals(mint).ok_or(Refusal::UnsupportedTokenProgram)?;
    let owner_account = build.associated_token_address(owner, mint.address(), &token_program)?;

    Ok(Side { mint: *mint.address(), token_program, decimals, owner_account, wrapped: None })
}

/// The decimals of a mint of either token program, or `None` for an account that is not a mint.
fn mint_decimals(mint: &AccountView) -> Option<u8> {
    let data = mint.try_borrow().ok()?;
    let is_mint =
        data.len() == MINT_LEN || (data.len() > ACCOUNT_TYPE && data.get(ACCOUNT_TYPE) == Some(&ACCOUNT_TYPE_MINT));

    is_mint.then(|| data.get(MINT_DECIMALS).copied()).flatten()
}

/// The pool's two mints, in order, as a request names them: wrapped SOL as the System program.
pub fn requested_mint(mint: Address) -> Address {
    match mint == WRAPPED_SOL {
        true => SYSTEM,
        false => mint,
    }
}

/// The pool, or a refusal when `pool` is not a Whirlpool or its mints are not `a` and `b` in order.
pub fn pool_of<'v>(
    pool: &'v AccountView,
    a: &Side,
    b: &Side,
) -> Result<pinocchio::account::Ref<'v, WhirlpoolHeadV1>, Stop> {
    let head = read::<WhirlpoolHeadV1>(pool).ok_or(Refusal::NotAWhirlpool)?;

    if head.mint_a() != a.mint || head.mint_b() != b.mint {
        return Err(Refusal::MintsNotInPool.into());
    }

    Ok(head)
}

/// The Whirlpool position that `position_account` holds for the mint `position`.
pub fn position_of<'v>(
    position_account: &'v AccountView,
    position: &Address,
) -> Result<pinocchio::account::Ref<'v, PositionV1>, Stop> {
    let state = read::<PositionV1>(position_account).ok_or(Refusal::NotAPosition)?;

    if state.position_mint() != *position {
        return Err(Refusal::NotAPosition.into());
    }

    Ok(state)
}

/// The token program of a position mint. A legacy position is an SPL Token mint, and a position with
/// token extensions is a Token-2022 mint.
pub fn position_token_program(position: &AccountView) -> Result<Address, Stop> {
    let program = [TOKEN, TOKEN_2022].into_iter().find(|program| position.owned_by(program));

    Ok(program.ok_or(Refusal::NotAPosition)?)
}

/// Refuses unless `account` is the owner's token account of the position mint, and holds it.
pub fn check_holds_position(
    account: &AccountView,
    owner: &Address,
    position: &Address,
    token_program: &Address,
) -> Result<(), Stop> {
    match token_slot(account)? {
        Slot::Initialized(token)
            if token
                .holding(owner, position, token_program)
                .is_some_and(|holding| holding.amount().is_ok_and(|amount| amount.raw() == 1)) =>
        {
            Ok(())
        }
        Slot::Initialized(_) | Slot::Uninitialized | Slot::Foreign => Err(Refusal::NotPositionOwner.into()),
    }
}

/// The tick array of `pool` that starts at `start`, at the program address of
/// `["tick_array", pool, start]` with the start in decimal text.
pub fn tick_array_address(build: &mut Build<'_>, pool: &Address, start: i32) -> Result<Address, BuildError> {
    let start = start.to_string();

    build.program_address(&[b"tick_array", pool.as_ref(), start.as_bytes()], &WHIRLPOOL_PROGRAM)
}

/// The starts of the tick arrays that hold the ends of `range`.
pub fn range_array_starts(range: TickRange, spacing: u16) -> Result<[i32; 2], Stop> {
    let spacing = core::num::NonZeroU16::new(spacing).ok_or(pinocchio::error::ProgramError::InvalidAccountData)?;
    let start = |tick| array_start(tick, spacing).ok_or(pinocchio::error::ProgramError::InvalidAccountData);

    Ok([start(range.lower)?, start(range.upper)?])
}

/// The accounts that a liquidity change names, in the order of `increase_liquidity_v2`.
pub struct LiquidityAccounts<'a> {
    pub pool: &'a Address,
    pub head: &'a WhirlpoolHeadV1,
    pub owner: &'a Address,
    pub position: &'a Address,
    pub position_token_account: &'a Address,
    pub a: &'a Side,
    pub b: &'a Side,
    pub arrays: [Address; 2],
}

impl LiquidityAccounts<'_> {
    /// `increase_liquidity_by_token_amounts_v2` and `decrease_liquidity_v2` take the same accounts.
    pub fn change_metas(&self) -> [Meta; 15] {
        let [lower, upper] = &self.arrays;

        [
            Meta::writable(self.pool),
            Meta::readonly(&self.a.token_program),
            Meta::readonly(&self.b.token_program),
            Meta::readonly(&MEMO),
            Meta::signer(self.owner),
            Meta::writable(self.position),
            Meta::readonly(self.position_token_account),
            Meta::readonly(&self.a.mint),
            Meta::readonly(&self.b.mint),
            Meta::writable(&self.a.owner_account),
            Meta::writable(&self.b.owner_account),
            Meta::writable(&self.head.vault_a()),
            Meta::writable(&self.head.vault_b()),
            Meta::writable(lower),
            Meta::writable(upper),
        ]
    }

    pub fn collect_metas(&self) -> [Meta; 13] {
        [
            Meta::readonly(self.pool),
            Meta::signer(self.owner),
            Meta::writable(self.position),
            Meta::readonly(self.position_token_account),
            Meta::readonly(&self.a.mint),
            Meta::readonly(&self.b.mint),
            Meta::writable(&self.a.owner_account),
            Meta::writable(&self.head.vault_a()),
            Meta::writable(&self.b.owner_account),
            Meta::writable(&self.head.vault_b()),
            Meta::readonly(&self.a.token_program),
            Meta::readonly(&self.b.token_program),
            Meta::readonly(&MEMO),
        ]
    }

    pub fn update_fees_metas(&self) -> [Meta; 4] {
        let [lower, upper] = &self.arrays;

        [Meta::writable(self.pool), Meta::writable(self.position), Meta::readonly(lower), Meta::readonly(upper)]
    }
}

/// `IncreaseLiquidityMethod::ByTokenAmounts`: the program buys the most liquidity that the maximums
/// allow at the live price, and fails unless the price is within the bounds.
pub fn increase_by_amounts_data(max_a: u64, max_b: u64, min_sqrt_price: u128, max_sqrt_price: u128) -> Vec<u8> {
    [
        &INCREASE_LIQUIDITY_BY_TOKEN_AMOUNTS_V2[..],
        &[0],
        &max_a.to_le_bytes(),
        &max_b.to_le_bytes(),
        &min_sqrt_price.to_le_bytes(),
        &max_sqrt_price.to_le_bytes(),
        &[NO_REMAINING_ACCOUNTS],
    ]
    .concat()
}

pub fn decrease_data(liquidity: u128, min_a: u64, min_b: u64) -> Vec<u8> {
    [
        &DECREASE_LIQUIDITY_V2[..],
        &liquidity.to_le_bytes(),
        &min_a.to_le_bytes(),
        &min_b.to_le_bytes(),
        &[NO_REMAINING_ACCOUNTS],
    ]
    .concat()
}

pub fn collect_fees_data() -> Vec<u8> {
    [&COLLECT_FEES_V2[..], &[NO_REMAINING_ACCOUNTS]].concat()
}

/// Whether the owner holds `amount` of a side: its lamports for SOL, with the rent of the wrapped
/// SOL account, or its token account's amount.
pub fn check_holds(
    side: &Side,
    account: &AccountView,
    owner: &Address,
    owner_lamports: u64,
    amount: u64,
) -> Result<(), Stop> {
    match &side.wrapped {
        Some(wrapped) => {
            if owner_lamports < amount {
                return Err(Refusal::InsufficientBalance.into());
            }

            match owner_lamports >= wrapped.lamports_needed(amount)? {
                true => Ok(()),
                false => Err(Refusal::NoSolForWrappedRent.into()),
            }
        }
        None => match token_account_amount(account, owner, &side.mint, &side.token_program)?.unwrap_or_default().raw()
            >= amount
        {
            true => Ok(()),
            false => Err(Refusal::InsufficientBalance.into()),
        },
    }
}

/// Opens the wrapped SOL account of a SOL side with `lamports`. A token side needs nothing before
/// it pays.
pub fn open_paying_side(build: &mut Build<'_>, side: &Side, lamports: u64) -> Result<(), BuildError> {
    match &side.wrapped {
        Some(wrapped) => build.open_wrapped_sol(wrapped, lamports),
        None => Ok(()),
    }
}

/// Opens the wrapped SOL account of a SOL side, or creates the owner's token account of a token side
/// idempotently, so the side can receive.
pub fn open_receiving_side(
    build: &mut Build<'_>,
    side: &Side,
    owner: &Address,
    account: &AccountView,
    owner_lamports: u64,
) -> Result<(), Stop> {
    match &side.wrapped {
        Some(wrapped) if owner_lamports < wrapped.lamports_needed(0)? => Err(Refusal::NoSolForWrappedRent.into()),
        Some(wrapped) => Ok(build.open_wrapped_sol(wrapped, 0)?),
        None => Ok(build.ensure_associated_token_account(account, owner, &side.mint, &side.token_program)?),
    }
}

/// Closes the wrapped SOL account of each SOL side, which returns its lamports to the owner.
pub fn close_sides(build: &mut Build<'_>, sides: [&Side; 2]) -> Result<(), BuildError> {
    sides.iter().filter_map(|side| side.wrapped.as_ref()).try_for_each(|wrapped| build.close_wrapped_sol(wrapped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_discriminators_are_anchors_instruction_discriminators() {
        let pinned = [
            ("open_position_with_token_extensions", OPEN_POSITION_WITH_TOKEN_EXTENSIONS),
            ("initialize_dynamic_tick_array", INITIALIZE_DYNAMIC_TICK_ARRAY),
            ("increase_liquidity_by_token_amounts_v2", INCREASE_LIQUIDITY_BY_TOKEN_AMOUNTS_V2),
            ("decrease_liquidity_v2", DECREASE_LIQUIDITY_V2),
            ("update_fees_and_rewards", UPDATE_FEES_AND_REWARDS),
            ("collect_fees_v2", COLLECT_FEES_V2),
            ("close_position", CLOSE_POSITION),
            ("close_position_with_token_extensions", CLOSE_POSITION_WITH_TOKEN_EXTENSIONS),
        ];

        for (name, discriminator) in pinned {
            let hash = solana_sha256_hasher::hash(alloc::format!("global:{name}").as_bytes()).to_bytes();
            assert_eq!(hash[..8], discriminator, "{name}");
        }
    }

    #[test]
    fn the_increase_data_is_the_borsh_layout_of_by_token_amounts() {
        let data = increase_by_amounts_data(7, 9, 11, 13);
        let band = sdp_intents_spec::whirlpool::DepositPriceBand::read(&data).unwrap().unwrap();
        assert_eq!((band.min_sqrt_x64, band.max_sqrt_x64), (11, 13));

        assert_eq!(data.len(), 8 + 1 + 8 + 8 + 16 + 16 + 1);
        assert_eq!(data[8], 0, "ByTokenAmounts is the first variant");
        assert_eq!(data[9..17], 7_u64.to_le_bytes());
        assert_eq!(data[25..41], 11_u128.to_le_bytes());
        assert_eq!(data[57], NO_REMAINING_ACCOUNTS);
    }

    #[test]
    fn the_decrease_data_is_the_borsh_layout_of_decrease_liquidity_v2() {
        let data = decrease_data(5, 6, 7);

        assert_eq!(data.len(), 8 + 16 + 8 + 8 + 1);
        assert_eq!(data[8..24], 5_u128.to_le_bytes());
        assert_eq!(data[32..40], 7_u64.to_le_bytes());
    }
}
