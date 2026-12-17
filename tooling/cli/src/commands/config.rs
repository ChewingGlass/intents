//! `intents init-registry`, `set-organizations-gated`, and `set-registry-admin`: the registry's
//! own config. Its upgrade authority creates it once, with organizations gated to the admin. The
//! admin's key then changes it, or with `--multisig` the admin vault's members propose the change as
//! `registry.setOrganizationsGated` or `registry.setAdmin`.

use std::path::PathBuf;

use serde_json::Value;

use intents_client::json::base58;
use intents_client::{Client, Keypair, Signer as _};
use intents_registry_client::{self as registry, RegistryInstruction};
use intents_spec::Address;

use crate::acting::Actor;
use crate::args::{address, keypair, rpc_url};
use crate::lint::Outcome;
use crate::output::Format;
use crate::proposing::{Multisig, Proposer};
use crate::registry::{instruction, send};
use crate::sync::RegistryIntent;
use crate::tree::Tree;

#[derive(clap::Args)]
pub struct InitArgs {
    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: String,

    /// The registry program's upgrade authority. It signs and pays.
    #[arg(long)]
    keypair: PathBuf,

    /// The key or vault that admits organizations.
    #[arg(long)]
    admin: String,

    /// The key that pauses definitions. Only the pause admin unpauses them.
    #[arg(long)]
    pause_authority: String,

    /// The key or vault that replaces the definition pause authority.
    #[arg(long)]
    pause_admin: String,
}

#[derive(clap::Args)]
pub struct AdminArgs {
    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: String,

    /// The admin, or with `--multisig` a member who can initiate.
    #[arg(long)]
    keypair: PathBuf,

    /// A multisig whose vault is the admin. The registry must hold the definitions of
    /// `multisig.propose` and the registry interfaces.
    #[arg(long)]
    multisig: Option<String>,

    /// With `--multisig`, approves and executes the proposal with the keypair. Only a member who
    /// meets the threshold alone can.
    #[arg(long, requires = "multisig")]
    execute: bool,

    /// The folder that holds the definitions that `--multisig` acts through.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,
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
    let created = registry::initialize_config(
        &signer,
        &signer,
        &address(&args.admin)?,
        &address(&args.pause_authority)?,
        &address(&args.pause_admin)?,
    )
    .map_err(|error| error.to_string())?;

    send(&client, &keypair, vec![instruction(&created)])?;
    println!("The registry config admits organizations only through {}.", args.admin);

    Ok(Outcome::Clean)
}

pub fn set_gate(args: &GateArgs) -> Result<Outcome, String> {
    let gated = args.gate == "on";
    let admin = Admin::new(&args.admin)?;
    let change = ConfigChange {
        interface: "registry.setOrganizationsGated",
        inputs: vec![("gated", Value::Bool(gated))],
        instruction: registry::set_config(
            &admin.address(),
            registry::ConfigChange { organizations_gated: Some(gated), admin: None },
        )
        .map_err(|error| error.to_string())?,
    };

    admin.submit(change, if gated { "Only the admin creates organizations." } else { "Anyone creates organizations." })
}

pub fn set_admin(args: &SetAdminArgs) -> Result<Outcome, String> {
    let new_admin = address(&args.new_admin)?;
    let admin = Admin::new(&args.admin)?;
    let change = ConfigChange {
        interface: "registry.setAdmin",
        inputs: vec![("newAdmin", Value::from(base58(&new_admin)))],
        instruction: registry::set_config(
            &admin.address(),
            registry::ConfigChange { admin: Some(new_admin), organizations_gated: None },
        )
        .map_err(|error| error.to_string())?,
    };

    admin.submit(change, &format!("The registry admin is {}.", args.new_admin))
}

/// One change to the config: the registry interface that a multisig proposes, with its inputs other
/// than `admin`, and the instruction that the admin's key sends.
struct ConfigChange {
    interface: &'static str,
    inputs: Vec<(&'static str, Value)>,
    instruction: RegistryInstruction,
}

/// The keypair that sends a change: the admin, or with `--multisig` a member of the admin vault.
struct Admin<'a> {
    args: &'a AdminArgs,
    keypair: Keypair,
    client: Client,
}

impl<'a> Admin<'a> {
    fn new(args: &'a AdminArgs) -> Result<Self, String> {
        Ok(Self { args, keypair: keypair(&args.keypair)?, client: Client::new(&args.rpc) })
    }

    fn address(&self) -> Address {
        Address(self.keypair.pubkey().to_bytes())
    }

    fn submit(&self, change: ConfigChange, done: &str) -> Result<Outcome, String> {
        let Some(multisig) = self.args.multisig.as_deref() else {
            send(&self.client, &self.keypair, vec![instruction(&change.instruction)])?;
            println!("{done}");

            return Ok(Outcome::Clean);
        };

        let tree = Tree::read(&self.args.root)?;
        let checked = crate::lint::check(&tree).map_err(|findings| findings.render(Format::Human))?;
        let actor = Actor {
            client: &self.client,
            catalog: checked.catalog(),
            settings: checked.settings(),
            keypair: &self.keypair,
        };
        let multisig = Multisig::read(&actor, address(multisig)?)?;
        let inputs = change.inputs.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
        let intent = RegistryIntent { interface: change.interface, signer: "admin", inputs };

        Proposer { actor: &actor, multisig, execute: self.args.execute }.propose(&intent)?;
        println!(
            "{}",
            if self.args.execute { done } else { "Proposed. The change runs when the multisig executes it." }
        );

        Ok(Outcome::Clean)
    }
}
