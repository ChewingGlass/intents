//! `POST /v1/endpoints/orca/whirlpools/route`: the remote read of `orca.whirlpools.swap.route`,
//! which picks the Whirlpool that pays the most for an exact input. The quote of one pool is in
//! `quote.rs`, over the same pricing.
//!
//! - The pools of the pair come from two `getProgramAccounts` calls, with mint A and mint B in
//!   each order. The list serves the pair for 60 seconds (`pairs.rs`).
//! - Each pool prices the amount with Orca's swap math, over the tick arrays that `build_swap_v1`
//!   names (`intents_orca_ticks`). A swap that leaves those arrays fails onchain, so it gets no price.
//! - The answer names the best pool as the read's one output, `pool`. It also holds the best
//!   pool's minimum at [`ROUTE_SLIPPAGE_BPS`], and every priced pool, best first. A client reads
//!   only `outputs`, because the read interface declares only `pool`.
//!
//! The answer is untrusted, as every read is. The swap's `minOut` bounds what the owner receives.

mod pairs;
mod pool;
mod pricing;
mod quote;
#[cfg(test)]
mod tests;

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};

use intents_chain::{BytesAt, CachedRpc, Freshness};
use intents_planner::json::{base58, from_base58};
use intents_spec::chain::whirlpool::WHIRLPOOL_PROGRAM;
use intents_spec::Address;

use crate::requests::endpoints::OrcaRouteInputs;
use crate::{ErrorCode, Service, ServiceError};

pub use pairs::OrcaPools;
use pairs::Pair;
use pool::Pool;
use pricing::{ranked, Fetched, PoolQuote, PoolWindow, Trade};
pub(crate) use quote::quote;

const SYSTEM_PROGRAM: Address = Address([0; 32]);
/// `So11111111111111111111111111111111111111112`.
const WRAPPED_SOL: Address = Address([
    6, 155, 136, 87, 254, 171, 129, 132, 251, 104, 127, 99, 70, 24, 192, 53, 218, 196, 57, 220, 26, 235, 59, 85, 152,
    160, 240, 0, 0, 0, 0, 1,
]);
/// The slippage of the route's minimum, as `token.swap.quote` takes by default.
const ROUTE_SLIPPAGE_BPS: u16 = 100;
/// Each pool takes five tick arrays of about 10 KB. The route prices the pools with the most
/// liquidity at their price first.
const MAX_PRICED_POOLS: usize = 16;

/// The swap that a route or a quote prices. SOL as the System program trades as wrapped SOL, as the
/// builder trades it.
struct SwapInputs {
    sell: Address,
    buy: Address,
    amount: NonZeroU64,
}

impl SwapInputs {
    fn parse(sell: &str, buy: &str, amount: &str) -> Result<Self, ServiceError> {
        let mint = |name: &str, text: &str| {
            from_base58(text)
                .map(traded_mint)
                .ok_or_else(|| ServiceError::invalid_request(format!("`{name}` is not a base58 address")))
        };
        let amount = amount
            .parse::<NonZeroU64>()
            .map_err(|_| ServiceError::invalid_request("`amount` is not a nonzero u64 in decimal"))?;

        Ok(Self { sell: mint("sell", sell)?, buy: mint("buy", buy)?, amount })
    }
}

fn traded_mint(mint: Address) -> Address {
    if mint == SYSTEM_PROGRAM {
        WRAPPED_SOL
    } else {
        mint
    }
}

pub(crate) async fn route(service: &Service, inputs: &OrcaRouteInputs) -> Result<Value, ServiceError> {
    let inputs = SwapInputs::parse(&inputs.sell, &inputs.buy, &inputs.amount)?;
    let pair = Pair::of(inputs.sell, inputs.buy)
        .ok_or_else(|| ServiceError::invalid_request("`sell` and `buy` trade as the same mint"))?;
    let listed = listed_pools(service, &pair).await?;
    let live = live_pools(&service.chain, &listed).await?;

    let windows: Vec<PoolWindow> = priced_first(live.pools)
        .into_iter()
        .filter_map(|pool| PoolWindow::of(pool, &inputs.sell, &inputs.buy))
        .collect();
    let addresses: Vec<Address> = windows.iter().flat_map(PoolWindow::accounts).collect();
    let fetched = fetch(&service.chain, &addresses).await?;

    let trade = Trade { amount: inputs.amount, slippage_bps: ROUTE_SLIPPAGE_BPS, unix_timestamp: live.unix_timestamp };
    let quotes = ranked(windows.iter().filter_map(|window| window.price(trade, &fetched)).collect());

    answer(&quotes)
}

async fn listed_pools(service: &Service, pair: &Pair) -> Result<Arc<[Address]>, ServiceError> {
    if let Some(pools) = service.orca_pools.cached(pair, Instant::now()) {
        return Ok(pools);
    }

    let mut pools = Vec::new();

    for [mint_a, mint_b] in pair.orders() {
        let matches = [
            BytesAt { offset: pool::TOKEN_MINT_A, bytes: &mint_a.0 },
            BytesAt { offset: pool::TOKEN_MINT_B, bytes: &mint_b.0 },
        ];
        pools.extend(service.chain.program_addresses(&WHIRLPOOL_PROGRAM, pool::WHIRLPOOL_LEN, &matches).await?);
    }

    let pools: Arc<[Address]> = Arc::from(pools);
    service.orca_pools.store(*pair, Arc::clone(&pools), Instant::now());

    Ok(pools)
}

/// The pools at this slot, and the clock that an adaptive fee reads.
struct LivePools {
    pools: Vec<Pool>,
    unix_timestamp: u64,
}

async fn live_pools(chain: &CachedRpc, listed: &[Address]) -> Result<LivePools, ServiceError> {
    let addresses: Vec<Address> = listed.iter().copied().chain([pool::CLOCK_SYSVAR]).collect();
    let fetched = fetch(chain, &addresses).await?;
    let unix_timestamp =
        fetched.get(&pool::CLOCK_SYSVAR).and_then(Option::as_ref).and_then(pool::clock_timestamp).ok_or_else(|| {
            ServiceError::new(axum::http::StatusCode::BAD_GATEWAY, ErrorCode::Rpc, "the clock does not read")
        })?;
    let pools = listed.iter().filter_map(|address| Pool::parse(*address, fetched.get(address)?.as_ref()?)).collect();

    Ok(LivePools { pools, unix_timestamp })
}

/// A pool with no liquidity at its price pays only from ticks away from it, so the route leaves
/// it out.
fn priced_first(mut pools: Vec<Pool>) -> Vec<Pool> {
    pools.retain(|pool| pool.state.liquidity > 0);
    pools.sort_by_key(|pool| core::cmp::Reverse(pool.state.liquidity));
    pools.truncate(MAX_PRICED_POOLS);

    pools
}

async fn fetch(chain: &CachedRpc, addresses: &[Address]) -> Result<Fetched, ServiceError> {
    let accounts = chain.accounts(addresses, Freshness::Live).await?;

    Ok(addresses.iter().copied().zip(accounts).collect())
}

fn answer(quotes: &[PoolQuote]) -> Result<Value, ServiceError> {
    let best = quotes
        .first()
        .ok_or_else(|| ServiceError::refused(ErrorCode::NoRoute, "no Orca pool of the pair prices the amount"))?;
    let pools: Vec<Value> = quotes
        .iter()
        .map(|quote| {
            json!({ "pool": base58(&quote.pool), "out": quote.out.to_string(), "minOut": quote.min_out.to_string() })
        })
        .collect();

    Ok(json!({
        "kind": "outputs",
        "outputs": { "pool": base58(&best.pool) },
        "minOut": best.min_out.to_string(),
        "slippageBps": ROUTE_SLIPPAGE_BPS,
        "pools": pools,
    }))
}
