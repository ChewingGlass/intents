use base64::Engine as _;
use sdp_intents_client::bunker::{Ed25519, OwnerScheme, OwnerSignatureBuf};
use sdp_intents_client::relay::ApprovedText;
use sdp_intents_planner::ProviderSignature;
use sdp_intents_spec::Address;
use serde::{Deserialize, Deserializer};

#[derive(Deserialize)]
pub(crate) struct SendRequest {
    #[serde(deserialize_with = "message")]
    pub message: Vec<u8>,
    #[serde(default)]
    pub unverified: Vec<usize>,
    #[serde(default, deserialize_with = "intents")]
    pub intents: Vec<Vec<u8>>,
    #[serde(default, deserialize_with = "presigned")]
    pub presigned: Vec<ProviderSignature>,
    #[serde(default, rename = "allowedSigners", deserialize_with = "allowed_signers")]
    pub allowed_signers: Option<Vec<Address>>,
    #[serde(default, deserialize_with = "labels")]
    pub labels: Option<Address>,
    /// The owner's signature of a bunker's text and the vault that runs it, which a relay with
    /// co-signers must carry.
    #[serde(default, rename = "bunkerText", deserialize_with = "bunker_text")]
    pub bunker_text: Option<ApprovedText>,
}

#[derive(Deserialize)]
struct BunkerText {
    #[serde(deserialize_with = "super::address")]
    owner: Address,
    #[serde(deserialize_with = "super::address")]
    vault: Address,
    signature: String,
}

#[derive(Deserialize)]
struct Presigned {
    #[serde(deserialize_with = "super::address")]
    address: Address,
    signature: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum KnownIntent {
    Base64(String),
    Planned { intent: String },
}

fn message<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
    decode(&String::deserialize(deserializer)?)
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

fn presigned<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<ProviderSignature>, D::Error> {
    Vec::<Presigned>::deserialize(deserializer)?
        .into_iter()
        .map(|entry| Ok(ProviderSignature { signer: entry.address, signature: signature(&entry.signature)? }))
        .collect()
}

fn allowed_signers<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<Address>>, D::Error> {
    Option::<Vec<String>>::deserialize(deserializer)?
        .map(|addresses| {
            addresses
                .iter()
                .map(|text| {
                    sdp_intents_client::json::from_base58(text)
                        .ok_or_else(|| serde::de::Error::custom("expected a base58 signer"))
                })
                .collect()
        })
        .transpose()
}

fn bunker_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<ApprovedText>, D::Error> {
    Option::<BunkerText>::deserialize(deserializer)?
        .map(|text| {
            Ok(ApprovedText { owner: text.owner, vault: text.vault, signature: owner_signature(&text.signature)? })
        })
        .transpose()
}

/// The owner's signature as a request names it: the base58 bytes of an Ed25519 owner's signature.
fn owner_signature<E: serde::de::Error>(text: &str) -> Result<OwnerSignatureBuf, E> {
    bs58::decode(text).into_vec().map(|bytes| OwnerSignatureBuf::new(Ed25519::KIND, bytes)).map_err(E::custom)
}

fn signature<E: serde::de::Error>(text: &str) -> Result<[u8; 64], E> {
    let mut signature = [0; 64];
    let written = bs58::decode(text).onto(&mut signature).map_err(E::custom)?;

    match written == signature.len() {
        true => Ok(signature),
        false => Err(E::custom("expected a 64-byte signature")),
    }
}

fn labels<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Address>, D::Error> {
    Option::<String>::deserialize(deserializer)?
        .map(|text| {
            sdp_intents_client::json::from_base58(&text)
                .ok_or_else(|| serde::de::Error::custom("expected a base58 label book"))
        })
        .transpose()
}
