//! The values that commands read from their arguments: a base58 address, a keypair file and an RPC
//! URL.

use std::path::Path;

use intents_client::json::from_base58;
use intents_client::rpc_key::with_env_key;
use intents_client::{read_keypair_file, Client, Keypair};
use intents_spec::Address;

pub fn address(text: &str) -> Result<Address, String> {
    from_base58(text).ok_or_else(|| format!("`{text}` is not an address"))
}

pub fn keypair(path: &Path) -> Result<Keypair, String> {
    read_keypair_file(path).map_err(|error| format!("cannot read the keypair `{}`: {error}", path.display()))
}

/// The RPC that a command reads, simulates and sends through.
#[derive(clap::Args)]
pub struct Rpc {
    /// The RPC URL. `RPC_KEY` is attached as `intents_client::rpc_key` says.
    #[arg(long = "rpc", env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    url: String,
}

impl Rpc {
    pub fn client(&self) -> Client {
        Client::new(&self.url)
    }
}

pub fn rpc_url(text: &str) -> Result<String, String> {
    Ok(with_env_key(text))
}
