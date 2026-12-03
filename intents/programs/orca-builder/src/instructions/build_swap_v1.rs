//! `build_swap_v1`: the owner's output token account when it does not exist, then one Whirlpool
//! `swap_v2` of `amount` of the input mint, for at least `min_output` of the output mint.

use alloc::string::ToString;
use alloc::vec::Vec;
use core::num::NonZeroU16;

use anchor_lang::prelude::*;
use pinocchio::error::ProgramError;
use sdp_intents_builder::account::read;
use sdp_intents_builder::programs::{MEMO, TOKEN, TOKEN_2022};
use sdp_intents_builder::token::token_account_amount;
use sdp_intents_builder::{Build, BuildError, Meta};

use crate::refusal::{finish, Refusal, Stop};
use crate::ticks::tick_array_starts;
use crate::whirlpool::{Direction, WhirlpoolHeadV1};
use crate::WHIRLPOOL_PROGRAM;

/// `sha256("global:swap_v2")[..8]`.
const SWAP_V2: [u8; 8] = [43, 4, 237, 11, 26, 201, 30, 98];
/// The price limits of `tick_math.rs`. A swap with the limit of its direction stops only at the minimum output.
const MIN_SQRT_PRICE_X64: u128 = 4_295_048_016;
const MAX_SQRT_PRICE_X64: u128 = 79_226_673_515_401_279_992_447_579_055;

/// The accounts of `orca.whirlpools.swap`, in its order. The pool is an optional input of
/// `token.swap`, and an implementation cannot name an optional input as an account. The builder
/// takes it in the data, and asks for its account with `MoreAccounts`.
#[derive(Accounts)]
pub struct BuildSwapV1 {
    pub owner: UncheckedAccount,
    pub input_mint: UncheckedAccount,
    pub output_mint: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildSwapV1Args<'a> {
    pub amount: u64,
    pub min_output: u64,
    pub pool: Option<[u8; 32]>,
    pub bumps: &'a [u8],
}

/// One side of the swap: a mint, its token program, and the owner's token account.
struct Side {
    mint: Address,
    token_program: Address,
    owner_account: Address,
}

pub(crate) fn handler(ctx: &mut Context<BuildSwapV1>, args: BuildSwapV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildSwapV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    let request =
        SwapRequest { amount: args.amount, min_output: args.min_output, pool: args.pool.map(Address::new_from_array) };

    finish(build_swap(&mut build, &ctx.accounts, &request), build)
}

struct SwapRequest {
    amount: u64,
    min_output: u64,
    pool: Option<Address>,
}

fn build_swap(build: &mut Build<'_>, accounts: &BuildSwapV1, request: &SwapRequest) -> core::result::Result<(), Stop> {
    let pool_address = request.pool.ok_or(Refusal::NoPool)?;

    let Some(pool_account) = build.require_accounts(&[pool_address])? else {
        return Ok(());
    };
    let [pool_view] = pool_account else {
        return Err(BuildError::WrongAccounts.into());
    };

    let pool = read::<WhirlpoolHeadV1>(pool_view).ok_or(Refusal::NotAWhirlpool)?;
    let owner = accounts.owner.address();
    let amount = request.amount;
    let direction =
        pool.direction(accounts.input_mint.address(), accounts.output_mint.address()).ok_or(Refusal::MintsNotInPool)?;

    if amount == 0 {
        return Err(Refusal::ZeroAmount.into());
    }

    let input = side(build, owner, accounts.input_mint.account())?;
    let output = side(build, owner, accounts.output_mint.account())?;

    let Some(owner_accounts) = build.require_accounts(&[input.owner_account, output.owner_account])? else {
        return Ok(());
    };
    let [owner_input, owner_output] = owner_accounts else {
        return Err(BuildError::WrongAccounts.into());
    };

    if token_account_amount(owner_input)?.unwrap_or(0) < amount {
        return Err(Refusal::InsufficientBalance.into());
    }

    build.create_associated_token_account_if_missing(owner_output, owner, &output.mint, &output.token_program)?;

    let swap = Swap { pool: &pool_address, head: &pool, owner, direction, input, output };
    let metas = swap.metas(build)?;
    build.instruction(&WHIRLPOOL_PROGRAM, &metas, &swap_data(amount, request.min_output, direction))?;

    Ok(())
}

/// The token program that owns `mint`, and the owner's associated token account for it.
fn side(build: &mut Build<'_>, owner: &Address, mint: &AccountView) -> core::result::Result<Side, Stop> {
    let token_program = [TOKEN, TOKEN_2022]
        .into_iter()
        .find(|program| mint.owned_by(program))
        .ok_or(Refusal::UnsupportedTokenProgram)?;
    let owner_account = build.associated_token_address(owner, mint.address(), &token_program)?;

    Ok(Side { mint: *mint.address(), token_program, owner_account })
}

/// What the `swap_v2` instruction names.
struct Swap<'a> {
    pool: &'a Address,
    head: &'a WhirlpoolHeadV1,
    owner: &'a Address,
    direction: Direction,
    input: Side,
    output: Side,
}

impl Swap<'_> {
    /// The accounts of `swap_v2`, in the order of `orca_whirlpools_client::instructions::SwapV2`.
    fn metas(&self, build: &mut Build<'_>) -> core::result::Result<[Meta; 15], Stop> {
        let [tick_array_0, tick_array_1, tick_array_2] = self.tick_arrays(build)?;
        let oracle = build.program_address(&[b"oracle", self.pool.as_ref()], &WHIRLPOOL_PROGRAM)?;
        let (a, b) = match self.direction {
            Direction::AToB => (&self.input, &self.output),
            Direction::BToA => (&self.output, &self.input),
        };

        Ok([
            Meta::readonly(&a.token_program),
            Meta::readonly(&b.token_program),
            Meta::readonly(&MEMO),
            Meta::signer(self.owner),
            Meta::writable(self.pool),
            Meta::readonly(&a.mint),
            Meta::readonly(&b.mint),
            Meta::writable(&a.owner_account),
            Meta::writable(&self.head.vault_a()),
            Meta::writable(&b.owner_account),
            Meta::writable(&self.head.vault_b()),
            Meta::writable(&tick_array_0),
            Meta::writable(&tick_array_1),
            Meta::writable(&tick_array_2),
            Meta::writable(&oracle),
        ])
    }

    /// The tick array of each start, at the program address of `["tick_array", pool, start]`,
    /// with the start in decimal text.
    fn tick_arrays(&self, build: &mut Build<'_>) -> core::result::Result<[Address; 3], Stop> {
        let spacing = NonZeroU16::new(self.head.tick_spacing()).ok_or(ProgramError::InvalidAccountData)?;
        let starts = tick_array_starts(self.head.tick_current_index(), spacing, self.direction)
            .ok_or(ProgramError::InvalidAccountData)?;
        let addresses = starts
            .iter()
            .map(|start| {
                build.program_address(
                    &[b"tick_array", self.pool.as_ref(), start.to_string().as_bytes()],
                    &WHIRLPOOL_PROGRAM,
                )
            })
            .collect::<core::result::Result<Vec<_>, _>>()?;

        <[Address; 3]>::try_from(addresses).map_err(|_| ProgramError::InvalidAccountData.into())
    }
}

/// An exact input of `amount`, with `min_output` as the program's minimum, and no remaining accounts.
fn swap_data(amount: u64, min_output: u64, direction: Direction) -> Vec<u8> {
    let (sqrt_price_limit, a_to_b) = match direction {
        Direction::AToB => (MIN_SQRT_PRICE_X64, true),
        Direction::BToA => (MAX_SQRT_PRICE_X64, false),
    };
    let flags = [u8::from(true), u8::from(a_to_b), 0];

    [&SWAP_V2[..], &amount.to_le_bytes(), &min_output.to_le_bytes(), &sqrt_price_limit.to_le_bytes(), &flags].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_discriminator_is_anchors_instruction_discriminator() {
        let hash = solana_sha256_hasher::hash(b"global:swap_v2").to_bytes();

        assert_eq!(hash[..8], SWAP_V2);
    }

    #[test]
    fn the_data_is_the_borsh_layout_of_swap_v2() {
        let data = swap_data(1_000, 990, Direction::BToA);

        assert_eq!(data.len(), 8 + 8 + 8 + 16 + 3);
        assert_eq!(data[16..24], 990u64.to_le_bytes());
        assert_eq!(data[24..40], MAX_SQRT_PRICE_X64.to_le_bytes());
        assert_eq!(data[40..], [1, 0, 0]);
    }
}
