//! `POST /v1/endpoints/orca/whirlpools/quote`: the remote read of `orca.whirlpools.swap.quote`
//! 2.0.0. It prices the amount in the one pool that the swap names, with the route's pricing, so
//! its `minOut` is the route's minimum for that pool at the same slippage. A spot price ignores the
//! ticks that the swap crosses, so it gives a shallow pool a minimum that the swap then fails.

use serde_json::{json, Value};

use intents_planner::json::from_base58;
use intents_spec::Address;

use super::pricing::{PoolQuote, PoolWindow, Trade};
use super::{fetch, live_pools, SwapInputs};
use crate::requests::endpoints::OrcaQuoteInputs;
use crate::{ErrorCode, Service, ServiceError};

/// Orca's slippage tolerance is at most the whole amount.
const MAX_SLIPPAGE_BPS: u16 = 10_000;

struct QuoteInputs {
    swap: SwapInputs,
    pool: Address,
    slippage_bps: u16,
}

impl QuoteInputs {
    fn parse(inputs: &OrcaQuoteInputs) -> Result<Self, ServiceError> {
        let swap = SwapInputs::parse(&inputs.sell, &inputs.buy, &inputs.amount)?;
        let pool =
            from_base58(&inputs.pool).ok_or_else(|| ServiceError::invalid_request("`pool` is not a base58 address"))?;
        let slippage_bps = inputs
            .slippage_bps
            .parse::<u16>()
            .ok()
            .filter(|bps| *bps <= MAX_SLIPPAGE_BPS)
            .ok_or_else(|| ServiceError::invalid_request("`slippageBps` is not a u16 of at most 10000"))?;

        Ok(Self { swap, pool, slippage_bps })
    }
}

pub(crate) async fn quote(service: &Service, inputs: &OrcaQuoteInputs) -> Result<Value, ServiceError> {
    let inputs = QuoteInputs::parse(inputs)?;
    let live = live_pools(&service.chain, &[inputs.pool]).await?;
    let pool = live
        .pools
        .into_iter()
        .next()
        .ok_or_else(|| ServiceError::refused(ErrorCode::NotAWhirlpool, "the pool is not an Orca Whirlpool"))?;
    let window = PoolWindow::of(pool, &inputs.swap.sell, &inputs.swap.buy)
        .ok_or_else(|| ServiceError::refused(ErrorCode::MintsNotInPool, "this pool does not trade these two tokens"))?;

    let addresses: Vec<Address> = window.accounts().collect();
    let fetched = fetch(&service.chain, &addresses).await?;
    let trade =
        Trade { amount: inputs.swap.amount, slippage_bps: inputs.slippage_bps, unix_timestamp: live.unix_timestamp };
    let quote = window.price(trade, &fetched).ok_or_else(|| {
        ServiceError::refused(ErrorCode::NoPrice, "the pool cannot fill the amount within the tick arrays of the swap")
    })?;

    Ok(answer(&quote))
}

pub(super) fn answer(quote: &PoolQuote) -> Value {
    json!({ "kind": "outputs", "outputs": { "minOut": quote.min_out.to_string() }, "out": quote.out.to_string() })
}
