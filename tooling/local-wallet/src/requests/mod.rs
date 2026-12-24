pub(crate) mod build;
mod send;

pub(crate) use build::BuildRequest;
pub(crate) use send::SendRequest;

use std::num::NonZeroU64;

use intents_planner::wire::base58;
use intents_spec::Address;
use serde::{de::DeserializeOwned, Deserialize};

use crate::WalletError;

#[derive(Deserialize)]
pub(crate) struct ShieldRequest {
    #[serde(deserialize_with = "base58::deserialize")]
    pub address: Address,
    pub lamports: NonZeroU64,
}

#[derive(Deserialize)]
pub(crate) struct AssetRequest {
    #[serde(deserialize_with = "base58::deserialize")]
    pub payer: Address,
    #[serde(deserialize_with = "base58::deserialize")]
    pub mint: Address,
}

pub(crate) fn parse<T: DeserializeOwned>(body: &serde_json::Value) -> Result<T, WalletError> {
    serde_json::from_value(body.clone()).map_err(|error| WalletError::invalid_request(error.to_string()))
}
