//! The identity that a Vector account stores, for `@intents/verifier`'s `vectorWallet`. A page reads
//! the account through its own RPC, so it learns the owner key of a wallet from the chain and not from
//! a service.
//!
//! The input is JSON: `{ "cluster": string, "address": base58, "owner": base58, "data": base64 }`,
//! where `owner` is the program that owns the account. The output is
//! `{ "wallet": { "systemWallet": base58, "verifier": base58, "key": base64, "index": number } }`, or
//! `{ "error": { code, message } }` for an account that holds no opened Vector wallet.

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use intents_check_call::vector::{VectorPrograms, VectorWallet};
use intents_planner::json::{base58, from_base58};
use intents_spec::chain::cluster::Cluster;
use serde_json::{json, Value};

pub(crate) fn vector_wallet_json(input: &[u8]) -> Value {
    match read(input) {
        Ok(wallet) => json!({ "wallet": wallet }),
        Err(message) => json!({ "error": { "code": "vectorWallet", "message": message } }),
    }
}

fn read(input: &[u8]) -> Result<Value, String> {
    let request: Value = serde_json::from_slice(input).map_err(|error| error.to_string())?;
    let field = |name: &str| request.get(name).and_then(Value::as_str).ok_or(format!("the input has no {name}"));
    let address = |name: &str| from_base58(field(name)?).ok_or(format!("the {name} is not a base58 address"));
    let cluster = Cluster::from_name(field("cluster")?).ok_or("the input names a cluster without a Vector build")?;
    let data = STANDARD.decode(field("data")?).map_err(|error| error.to_string())?;
    let wallet =
        VectorWallet::read(VectorPrograms::for_cluster(cluster), address("address")?, address("owner")?, &data)?;

    Ok(json!({
        "systemWallet": base58(&wallet.addresses.system),
        "verifier": base58(&wallet.verifier),
        "key": STANDARD.encode(wallet.key),
        "index": wallet.tail.index,
    }))
}
