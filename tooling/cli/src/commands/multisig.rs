//! `intents multisig-create`: creates a multisig of the keypair and any `--member` through the
//! `multisig.create` interface, for `apply --multisig` and the multisig e2e on a local surfnet. The
//! keypair pays, and a fresh key is the multisig's create key.

use std::path::PathBuf;

use serde_json::{Map, Value};

use intents_client::json::base58;
use intents_client::{Client, Keypair, Signer as _};

use crate::acting::Actor;
use crate::args::{address, keypair, rpc_url};
use crate::error::CliError;
use crate::lint::Outcome;
use crate::output::Format;
use crate::tree::Tree;

#[derive(clap::Args)]
pub struct MultisigCreateArgs {
    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: String,

    /// The keypair of the first member, which creates the multisig and pays.
    #[arg(long)]
    keypair: PathBuf,

    /// Another member's address. Repeat it for each member.
    #[arg(long = "member")]
    members: Vec<String>,

    /// The approvals that a transaction needs.
    #[arg(long, default_value = "1")]
    threshold: u16,

    /// The folder that holds `<organization>/<kind>/<name>/<version>.json`.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,
}

pub fn run(args: &MultisigCreateArgs) -> Result<Outcome, CliError> {
    let member = keypair(&args.keypair)?;
    let create_key = Keypair::new();
    let client = Client::new(&args.rpc);
    let tree = Tree::read(&args.root)?;
    let checked = crate::lint::check(&tree).map_err(|findings| findings.render(Format::Human))?;
    let actor = Actor { client: &client, catalog: checked.catalog(), settings: checked.settings(), keypair: &member };

    let others = args.members.iter().map(|member| address(member).map(|member| Value::from(base58(&member))));
    let members =
        [Ok(Value::from(base58(&actor.address())))].into_iter().chain(others).collect::<Result<Vec<_>, _>>()?;
    let inputs: Map<String, Value> = [
        ("creator", Value::from(base58(&actor.address()))),
        ("createKey", Value::from(create_key.pubkey().to_string())),
        ("members", Value::Array(members)),
        ("threshold", Value::from(args.threshold.to_string())),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect();

    let intent = actor.intent(&actor.action("multisig.create")?, inputs)?;
    let sent = actor.send(intent, &[], &[&create_key])?;
    let multisig = sent.outputs.get("multisig").cloned().ok_or("the plan names no multisig")?;
    let state = actor.read("multisig.state", [("multisig".to_owned(), multisig.clone())].into_iter().collect())?;

    println!("multisig {}", multisig.as_str().unwrap_or_default());
    println!("vault {}", state.get("vault").and_then(Value::as_str).unwrap_or_default());
    println!("signature {}", sent.signature);

    Ok(Outcome::Clean)
}
