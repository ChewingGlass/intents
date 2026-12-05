//! `sdp-intents init-registry`, `set-organizations-gated`, and `set-registry-admin`: the registry's
//! own config. Its upgrade authority creates it once, with organizations gated to the admin. The
//! admin's key then changes it. No registry interface covers the config, so a multisig cannot
//! propose a change to it through an intent.

use std::path::PathBuf;

use sdp_intents_client::json::base58;
use sdp_intents_client::{Client, Keypair, Signer as _};
use sdp_intents_registry_client::{self as registry, RegistryInstruction};
use sdp_intents_spec::Address;

use crate::args::{address, keypair};
use crate::lint::Outcome;
use crate::registry::{instruction, send};

#[derive(clap::Args)]
pub struct InitArgs {
    #[arg(long)]
    rpc: String,

    /// The registry program's upgrade authority. It signs and pays.
    #[arg(long)]
    keypair: PathBuf,

    /// The key or vault that admits organizations.
    #[arg(long)]
    admin: String,
}

#[derive(clap::Args)]
pub struct AdminArgs {
    #[arg(long)]
    rpc: String,

    /// The admin.
    #[arg(long)]
    keypair: PathBuf,
}

#[derive(clap::Args)]
pub struct GateArgs {
    #[command(flatten)]
    admin: AdminArgs,

    /// `on` lets only the admin create organizations. `off` lets anyone.
    #[arg(value_parser = ["on", "off"])]
    gate: String,
}

#[derive(clap::Args)]
pub struct SetAdminArgs {
    #[command(flatten)]
    admin: AdminArgs,

    /// The new admin.
    new_admin: String,
}

/// Creates the config once. When it exists, prints its admin and changes nothing, so a setup script
/// can run again.
pub fn init(args: &InitArgs) -> Result<Outcome, String> {
    let client = Client::new(&args.rpc);
    let config_address = registry::config_address().map_err(|error| error.to_string())?;
    let existing = client.accounts(&[config_address]).map_err(|error| error.to_string())?.into_iter().next().flatten();

    if let Some(account) = existing {
        let config = registry::ConfigView::parse(&account.data).map_err(|error| error.to_string())?;
        let gate = if config.organizations_gated() { "gates" } else { "does not gate" };
        println!("The registry config exists. Its admin is {}, and it {gate} organizations.", base58(config.admin()));

        return Ok(Outcome::Clean);
    }

    let keypair = keypair(&args.keypair)?;
    let signer = Address(keypair.pubkey().to_bytes());
    let created =
        registry::initialize_config(&signer, &signer, &address(&args.admin)?).map_err(|error| error.to_string())?;

    send(&client, &keypair, vec![instruction(&created)])?;
    println!("The registry config admits organizations only through {}.", args.admin);

    Ok(Outcome::Clean)
}

pub fn set_gate(args: &GateArgs) -> Result<Outcome, String> {
    let gated = args.gate == "on";
    let admin = AdminSender::new(&args.admin)?;
    let built = registry::set_organizations_gated(&admin.admin, gated).map_err(|error| error.to_string())?;

    admin.submit(&built, if gated { "Only the admin creates organizations." } else { "Anyone creates organizations." })
}

pub fn set_admin(args: &SetAdminArgs) -> Result<Outcome, String> {
    let admin = AdminSender::new(&args.admin)?;
    let built =
        registry::set_registry_admin(&admin.admin, &address(&args.new_admin)?).map_err(|error| error.to_string())?;

    admin.submit(&built, &format!("The registry admin is {}.", args.new_admin))
}

/// The admin's key, which signs and pays.
struct AdminSender {
    admin: Address,
    client: Client,
    keypair: Keypair,
}

impl AdminSender {
    fn new(args: &AdminArgs) -> Result<Self, String> {
        let keypair = keypair(&args.keypair)?;

        Ok(Self { admin: Address(keypair.pubkey().to_bytes()), client: Client::new(&args.rpc), keypair })
    }

    fn submit(&self, built: &RegistryInstruction, done: &str) -> Result<Outcome, String> {
        send(&self.client, &self.keypair, vec![instruction(built)])?;
        println!("{done}");

        Ok(Outcome::Clean)
    }
}
