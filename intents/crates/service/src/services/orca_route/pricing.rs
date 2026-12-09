//! The price of an exact input in one pool: Orca's swap math over the tick arrays that the swap's
//! build names.

use std::collections::HashMap;
use std::num::NonZeroU64;

use orca_whirlpools_core::{swap_quote_by_input_token, TickArrayFacade, TickArrays};
use sdp_intents_engine::find_program_address;
use sdp_intents_planner::Account;
use sdp_intents_spec::whirlpool::WHIRLPOOL_PROGRAM;
use sdp_intents_spec::Address;

use super::pool::{self, Direction, Pool};
use super::window::tick_array_starts;

/// The slippage of the quoted minimum, as `token.swap.quote` takes by default.
pub(super) const SLIPPAGE_BPS: u16 = 100;

/// Each account that a fetch read. `None` is an account that does not exist.
pub(super) type Fetched = HashMap<Address, Option<Account>>;

/// A pool, the direction of the swap in it, and the accounts that its price reads.
pub(super) struct PoolWindow {
    pool: Pool,
    direction: Direction,
    starts: Vec<i32>,
    tick_arrays: Vec<Address>,
    oracle: Option<Address>,
}

/// What a pool pays for the amount, and that output less [`SLIPPAGE_BPS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PoolQuote {
    pub pool: Address,
    pub out: u64,
    pub min_out: u64,
}

/// What one price reads besides its window's accounts.
#[derive(Clone, Copy)]
pub(super) struct Trade {
    pub amount: NonZeroU64,
    pub unix_timestamp: u64,
}

impl PoolWindow {
    /// `None` when the pool does not trade `sell` for `buy`.
    pub fn of(pool: Pool, sell: &Address, buy: &Address) -> Option<Self> {
        let direction = pool.direction(sell, buy)?;
        let starts = tick_array_starts(pool.state.tick_current_index, pool.tick_spacing, direction)?;
        let tick_arrays = starts
            .iter()
            .map(|start| {
                let start = start.to_string();
                find_program_address(&[b"tick_array", &pool.address.0, start.as_bytes()], &WHIRLPOOL_PROGRAM)
            })
            .collect::<Option<Vec<_>>>()?;
        let oracle = match pool.has_adaptive_fee() {
            true => Some(find_program_address(&[b"oracle", &pool.address.0], &WHIRLPOOL_PROGRAM)?),
            false => None,
        };

        Some(Self { pool, direction, starts, tick_arrays, oracle })
    }

    pub fn accounts(&self) -> impl Iterator<Item = Address> + '_ {
        self.tick_arrays.iter().copied().chain(self.oracle)
    }

    /// `None` when an account does not read, or when the swap leaves the window.
    pub fn price(&self, trade: Trade, fetched: &Fetched) -> Option<PoolQuote> {
        let arrays = self
            .starts
            .iter()
            .zip(&self.tick_arrays)
            .map(|(start, address)| pool::tick_array(*start, fetched.get(address)?.as_ref()))
            .collect::<Option<Vec<_>>>()?;
        let oracle = match self.oracle {
            Some(address) => Some(pool::oracle(fetched.get(&address)?.as_ref()?)?),
            None => None,
        };

        let quote = swap_quote_by_input_token(
            trade.amount.get(),
            self.direction == Direction::AToB,
            SLIPPAGE_BPS,
            self.pool.state,
            oracle,
            sequence(arrays)?,
            trade.unix_timestamp,
            None,
            None,
        )
        .ok()?;

        Some(PoolQuote { pool: self.pool.address, out: quote.token_est_out, min_out: quote.token_min_out })
    }
}

fn sequence(arrays: Vec<TickArrayFacade>) -> Option<TickArrays> {
    match arrays.as_slice() {
        [one] => Some(TickArrays::One(*one)),
        [one, two] => Some(TickArrays::Two(*one, *two)),
        [one, two, three] => Some(TickArrays::Three(*one, *two, *three)),
        [one, two, three, four] => Some(TickArrays::Four(*one, *two, *three, *four)),
        [one, two, three, four, five] => Some(TickArrays::Five(*one, *two, *three, *four, *five)),
        _ => None,
    }
}

/// The quotes with the most output first. Pools that pay the same amount order by address, so the
/// route does not depend on the order of the listing.
pub(super) fn ranked(mut quotes: Vec<PoolQuote>) -> Vec<PoolQuote> {
    quotes.sort_by(|one, other| other.out.cmp(&one.out).then_with(|| one.pool.0.cmp(&other.pool.0)));

    quotes
}
