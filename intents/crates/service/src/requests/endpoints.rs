//! The bodies of the service's own remote recipes, in the request form of `DESIGN.md`, 4.20. A
//! body also holds `spec`, `interface` and `implementation`, which the endpoint does not read.
use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct OrcaRouteRequest {
    pub inputs: OrcaRouteInputs,
}

/// Addresses in base58 and the amount in decimal base units, as a remote call writes them.
#[derive(Deserialize)]
pub(crate) struct OrcaRouteInputs {
    pub sell: String,
    pub buy: String,
    pub amount: String,
}

#[derive(Deserialize)]
pub(crate) struct OrcaQuoteRequest {
    pub inputs: OrcaQuoteInputs,
}

/// The inputs of `token.swap.quote` 2.0.0 and the Orca quote's own `pool`.
#[derive(Deserialize)]
pub(crate) struct OrcaQuoteInputs {
    pub sell: String,
    pub buy: String,
    pub amount: String,
    pub pool: String,
    #[serde(rename = "slippageBps")]
    pub slippage_bps: String,
}
