//! `sdp-intents plan` and `sdp-intents apply`: compare the definitions with the registry, then print
//! or send the steps that make the registry hold them. The key that runs them writes each buffer.
//! It is also the authority that signs and pays every other step, unless `--multisig` names a
//! multisig, whose vault is the authority. Then `apply` proposes the next of those steps to the
//! multisig as a registry intent nested in `multisig.propose`, and stops, because a later step can
//! need it. The members approve and execute it, and `apply` runs again. With `--execute`, a member
//! who meets the threshold alone runs every step. A step that no registry interface covers needs
//! the authority's key.

use std::collections::HashMap;
use std::path::PathBuf;

use sdp_intents_client::{Client, Keypair, Signer as _};
use sdp_intents_planner::{Account, AccountMeta, Budget, Instruction, Transaction};
use sdp_intents_registry_client::{RegistryInstruction, REGISTRY_PROGRAM};
use sdp_intents_spec::Address;

use crate::acting::Actor;
use crate::args::{address, keypair, rpc_url};
use crate::lint::{CheckedTree, Outcome};
use crate::output::Format;
use crate::proposing::{Multisig, Proposer};
use crate::sync::{Step, StepSigner, Sync};
use crate::tree::Tree;

use super::batching::{buffers_are_distinct, is_write, send_packed, send_parallel, writes};

/// The budget of each registry transaction. The largest, `publish`, hashes a document of at most
/// 10,000 bytes.
pub(crate) const REGISTRY_BUDGET: Budget =
    Budget { compute_unit_limit: 400_000, loaded_accounts_data_size_limit: 16 * 1024 * 1024, heap_size: 32 * 1024 };

#[derive(clap::Args)]
pub struct SyncArgs {
    /// The cluster that holds the registry.
    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    pub(crate) rpc: String,

    /// The keypair that writes each buffer. Without `--multisig`, it is also the authority.
    #[arg(long)]
    keypair: PathBuf,

    /// A multisig, whose vault is the authority. The keypair must be a member who can initiate. The
    /// registry must hold the definitions of `multisig.propose` and the registry interfaces.
    #[arg(long)]
    multisig: Option<String>,

    /// With `--multisig`, approves and executes each proposal with the keypair. Only a member who
    /// meets the threshold alone can, as on a local multisig.
    #[arg(long, requires = "multisig")]
    execute: bool,

    /// Publishes only this organization's documents. The others in the tree still name the
    /// interfaces that `--multisig` acts through.
    #[arg(long)]
    organization: Option<String>,

    /// The folder that holds `<organization>/<kind>/<name>/<version>.json`.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,

    /// How many buffer writes `apply` sends at once. Any write creates its buffer, so the writes
    /// of every step go first, before the steps that publish them.
    #[arg(long, default_value_t = 1)]
    pub(crate) parallel_writes: usize,

    /// The most steps that `apply` sends in one transaction, in order. A transaction of several
    /// steps that the cluster refuses is sent again as one transaction per step, so a failure
    /// names its step.
    #[arg(long, default_value_t = 1)]
    pub(crate) steps_per_transaction: usize,
}

pub fn plan(args: &SyncArgs) -> Result<Outcome, String> {
    let client = Client::new(&args.rpc);
    let steps = planned(args, &client)?.steps;

    if steps.is_empty() {
        println!("The registry holds every definition.");
    }

    for step in &steps {
        let count = step.transactions.len();
        println!("{} ({count} transaction{})", step.description, if count == 1 { "" } else { "s" });
    }

    Ok(Outcome::Clean)
}

pub fn apply(args: &SyncArgs) -> Result<Outcome, String> {
    let client = Client::new(&args.rpc);
    let Planned { keypair, checked, multisig, steps } = planned(args, &client)?;
    let actor = Actor { client: &client, catalog: checked.catalog(), settings: checked.settings(), keypair: &keypair };
    let proposer = multisig.map(|multisig| Proposer { actor: &actor, multisig, execute: args.execute });

    // A proposal without `--execute` stops `apply` after its step, so the writes of later steps wait.
    let written_first =
        (proposer.is_none() || args.execute) && args.parallel_writes > 1 && buffers_are_distinct(&steps);

    if written_first {
        let writes: Vec<_> = steps.iter().flat_map(writes).collect();
        send_parallel(args, &keypair, &writes)?;
    }

    if written_first && proposer.is_none() && args.steps_per_transaction > 1 {
        send_packed(&client, &keypair, &steps, args.steps_per_transaction)?;
        println!("The registry holds every definition.");

        return Ok(Outcome::Clean);
    }

    for step in &steps {
        let remaining = step.transactions.iter().filter(|transaction| !(written_first && is_write(transaction)));

        for transaction in remaining {
            match (transaction.signer, &proposer) {
                (StepSigner::Authority, Some(proposer)) => {
                    let intent = transaction.intent.as_ref().ok_or_else(|| {
                        format!(
                            "{}: no registry interface covers this step, so it needs the authority's key",
                            step.description
                        )
                    })?;

                    proposer.propose(intent).map_err(|error| format!("{}: {error}", step.description))?;

                    if !args.execute {
                        println!(
                            "{}: proposed. Each later step can need it, so run `apply` again once it executes.",
                            step.description
                        );
                        return Ok(Outcome::Clean);
                    }
                }
                _ => {
                    let instructions = transaction.instructions.iter().map(instruction).collect();
                    send(&client, &keypair, instructions).map_err(|error| format!("{}: {error}", step.description))?;
                }
            }
        }

        println!("{}", step.description);
    }

    println!("The registry holds every definition.");

    Ok(Outcome::Clean)
}

pub(crate) fn send(client: &Client, keypair: &Keypair, instructions: Vec<Instruction>) -> Result<(), String> {
    let transaction = Transaction {
        fee_payer: Address(keypair.pubkey().to_bytes()),
        instructions,
        budget: REGISTRY_BUDGET,
        priority_fee_lamports: 0,
    };

    client.send(&transaction, &[keypair]).map(|_| ()).map_err(|error| error.to_string())
}

/// The signer, the checked tree, the multisig, and the steps that the registry still needs.
struct Planned {
    keypair: Keypair,
    checked: CheckedTree,
    multisig: Option<Multisig>,
    steps: Vec<Step>,
}

fn planned(args: &SyncArgs, client: &Client) -> Result<Planned, String> {
    let keypair = keypair(&args.keypair)?;
    let tree = Tree::read(&args.root)?;
    let checked = match crate::lint::check(&tree) {
        Ok(checked) => checked,
        Err(findings) => {
            print!("{}", findings.render(Format::Human));
            return Err("the definitions have findings, so they cannot be published".to_owned());
        }
    };

    let addresses = [Sync::addresses(checked.catalog())?, Sync::list_addresses(checked.lists())?].concat();
    let mut accounts = read_accounts(client, addresses)?;
    let neighbours = Sync::neighbour_addresses(checked.catalog(), &accounts)?;
    accounts.extend(read_accounts(client, neighbours)?);

    let writer = Address(keypair.pubkey().to_bytes());
    let multisig = args.multisig.as_deref().map(address).transpose()?;
    let multisig = multisig
        .map(|multisig| {
            let actor = Actor { client, catalog: checked.catalog(), settings: checked.settings(), keypair: &keypair };

            Multisig::read(&actor, multisig)
        })
        .transpose()?;
    let authority = multisig.as_ref().map_or(writer, |multisig| multisig.vault);

    let sync = Sync {
        catalog: checked.catalog(),
        organizations: &checked.settings().organizations,
        indexes: &checked.settings().indexes,
        lists: checked.lists(),
        accounts: &accounts,
        writer,
        authority,
        by_intents: multisig.is_some(),
        organization: args.organization.as_deref(),
    };

    let steps = sync.steps()?;

    Ok(Planned { keypair, checked, multisig, steps })
}

/// The accounts that exist, in one batched read. An empty list sends no request.
fn read_accounts(client: &Client, addresses: Vec<Address>) -> Result<HashMap<Address, Account>, String> {
    let fetched = client.accounts(&addresses).map_err(|error| error.to_string())?;

    Ok(addresses
        .into_iter()
        .zip(fetched)
        .filter_map(|(address, account)| account.map(|account| (address, account)))
        .collect())
}

pub(crate) fn instruction(instruction: &RegistryInstruction) -> Instruction {
    Instruction {
        program: REGISTRY_PROGRAM,
        accounts: instruction
            .accounts
            .iter()
            .map(|meta| AccountMeta { address: meta.address, role: meta.role })
            .collect(),
        data: instruction.data.clone(),
    }
}
