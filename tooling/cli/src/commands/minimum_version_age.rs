//! `intents set-minimum-version-age`: sets how long a scope waits before its wallets use a new
//! version, in seconds, or a new builder deploy, in slots (`DESIGN.md`, 4.7.7). A higher minimum
//! applies at once. A lower minimum of either waits for the scope's loosening delay.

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

    /// The seconds that a version waits after its release. Zero is no minimum.
    #[arg(long)]
    seconds: u64,

    /// The slots that a builder deploy waits, because the program data records a deploy only as a
    /// slot. Zero is no minimum. The time of a slot changes, so the CLI converts no time to slots.
    #[arg(long)]
    builder_slots: u64,
}

pub fn run(args: &MinimumVersionAgeArgs) -> Result<Outcome, CliError> {
    let client = args.rpc.client();
    let authority = keypair(&args.keypair)?;
    let update = ScopeUpdate::SetMinimumVersionAge { version_seconds: args.seconds, builder_slots: args.builder_slots };
    let built = registry::update_scope(&args.scope, &Address(authority.pubkey().to_bytes()), update)?;

    send(&client, &authority, vec![instruction(&built)])?;
    println!(
        "Sent the minimum ages of {}: {} seconds for a version and {} slots for a builder deploy. A lower minimum waits for the scope's loosening delay.",
        base58(&args.scope),
        args.seconds,
        args.builder_slots
    );

    Ok(Outcome::Clean)
}
