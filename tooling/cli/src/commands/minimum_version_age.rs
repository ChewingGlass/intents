//! `intents set-minimum-version-age`: sets how long a scope waits before its wallets use a new
//! version or a new builder deploy (`DESIGN.md`, 4.7.7). A higher minimum applies at once. A lower
//! minimum waits for the scope's loosening delay.

use std::path::PathBuf;

use intents_client::json::base58;
use intents_client::Signer as _;
use intents_registry_client::{self as registry, ScopeUpdate};
use intents_spec::Address;

use crate::args::{address, keypair, Rpc};
use crate::error::CliError;
use crate::lint::Outcome;
use crate::registry::{instruction, send};

#[derive(clap::Args)]
pub struct MinimumVersionAgeArgs {
    #[command(flatten)]
    rpc: Rpc,

    /// The scope's authority. It signs and pays.
    #[arg(long)]
    keypair: PathBuf,

    #[arg(long, value_parser = address)]
    scope: Address,

    /// The minimum in slots. Zero is no minimum. The time of a slot changes, so the CLI converts no
    /// time to slots.
    #[arg(long)]
    slots: u64,
}

pub fn run(args: &MinimumVersionAgeArgs) -> Result<Outcome, CliError> {
    let client = args.rpc.client();
    let authority = keypair(&args.keypair)?;
    let update = ScopeUpdate::SetMinimumVersionAge(args.slots);
    let built = registry::update_scope(&args.scope, &Address(authority.pubkey().to_bytes()), update)?;

    send(&client, &authority, vec![instruction(&built)])?;
    println!(
        "Sent the minimum version age of {} as {} slots. A lower minimum waits for the scope's loosening delay.",
        base58(&args.scope),
        args.slots
    );

    Ok(Outcome::Clean)
}
