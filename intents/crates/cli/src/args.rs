//! The values that commands read from their arguments: a base58 address, a keypair file and an RPC
//! URL.

use std::path::Path;

use sdp_intents_client::json::from_base58;
use sdp_intents_client::rpc_key::with_env_key;
use sdp_intents_client::{read_keypair_file, Keypair};
use sdp_intents_spec::Address;

pub fn address(text: &str) -> Result<Address, String> {
    from_base58(text).ok_or_else(|| format!("`{text}` is not an address"))
}

pub fn keypair(path: &Path) -> Result<Keypair, String> {
    read_keypair_file(path).map_err(|error| format!("cannot read the keypair `{}`: {error}", path.display()))
}

/// An `--rpc` value, or `RPC_URL` without the flag, with `RPC_KEY` attached as
/// `sdp_intents_client::rpc_key` says.
pub fn rpc_url(text: &str) -> Result<String, String> {
    Ok(with_env_key(text))
}
