use base64::Engine as _;
use intents_planner::ProviderSignature;
use intents_spec::Address;
use serde::{Deserialize, Deserializer};

#[derive(Deserialize)]
pub(crate) struct SendRequest {
    #[serde(deserialize_with = "intents_planner::wire::base64::deserialize")]
    pub message: Vec<u8>,
    #[serde(default)]
    pub unverified: Vec<usize>,
    #[serde(default, deserialize_with = "intents")]
    pub intents: Vec<Vec<u8>>,
    #[serde(default)]
    pub presigned: Vec<ProviderSignature>,
    #[serde(default, rename = "allowedSigners", deserialize_with = "allowed_signers")]
    pub allowed_signers: Option<Vec<Address>>,
    #[serde(default, deserialize_with = "labels")]
    pub labels: Option<Address>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum KnownIntent {
    Base64(String),
    Planned { intent: String },
}

fn decode<E: serde::de::Error>(text: &str) -> Result<Vec<u8>, E> {
    base64::engine::general_purpose::STANDARD.decode(text).map_err(E::custom)
}

fn intents<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Vec<u8>>, D::Error> {
    Vec::<KnownIntent>::deserialize(deserializer)?
        .into_iter()
        .map(|intent| match intent {
            KnownIntent::Base64(text) | KnownIntent::Planned { intent: text } => decode(&text),
        })
        .collect()
}

fn allowed_signers<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<Address>>, D::Error> {
    Option::<Vec<String>>::deserialize(deserializer)?
        .map(|addresses| {
            addresses
                .iter()
                .map(|text| {
                    intents_client::json::from_base58(text)
                        .ok_or_else(|| serde::de::Error::custom("expected a base58 signer"))
                })
                .collect()
        })
        .transpose()
}

fn labels<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Address>, D::Error> {
    Option::<String>::deserialize(deserializer)?
        .map(|text| {
            intents_client::json::from_base58(&text)
                .ok_or_else(|| serde::de::Error::custom("expected a base58 label book"))
        })
        .transpose()
}
