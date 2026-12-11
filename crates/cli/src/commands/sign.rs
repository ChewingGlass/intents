//! `sdp-intents verify` and `sdp-intents send`: act as the signer of a plan that `prepare` printed.
//! Both render the message from the compiled transaction and the registry, never from the plan, and
//! list each instruction that no segment holds. A plan of instructions alone compiles to a
//! transaction of `--version`, with a recent blockhash.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde_json::Value;

use sdp_intents_client::{json, plan_request, remote, Client, Keypair, MessageVersion, Signer, WireMessage};
use sdp_intents_planner::json::presigned_from_json;
use sdp_intents_planner::{Budget, ProviderSignature, Transaction, VerifiedTransaction};
use sdp_intents_spec::Address;

use crate::args::{address, keypair, rpc_url};
use crate::lint::Outcome;
use crate::tree::Tree;

#[derive(clap::Args)]
pub struct VerifyArgs {
    /// The plan, as `prepare` prints it.
    plan: PathBuf,

    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: String,

    /// The independently operated RPC that confirms signing inputs.
    #[arg(long, env = "SIGNING_RPC_URL", hide_env_values = true)]
    signing_rpc: Option<String>,

    /// The locally chosen transaction signer whose address book can appear in the review.
    #[arg(long, value_parser = address)]
    reviewer: Option<Address>,

    /// The original request file, obtained separately from a provider's plan.
    #[arg(long)]
    request: Option<PathBuf>,

    /// The definitions that a provider's transaction is planned again against.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,

    #[command(flatten)]
    compile: CompileArgs,
}

/// How a plan of instructions alone compiles to a transaction.
#[derive(clap::Args)]
pub struct CompileArgs {
    /// The version of the transaction: `legacy`, `0`, or `1`.
    #[arg(long, default_value = "1", value_parser = parse_version)]
    version: MessageVersion,

    /// A lookup table of a v0 transaction. Repeat it for each table.
    #[arg(long = "lookup-table", value_parser = address)]
    lookup_tables: Vec<Address>,
}

#[derive(clap::Args)]
pub struct SendArgs {
    /// The plan, as `prepare` prints it.
    plan: PathBuf,

    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: String,

    /// The independently operated RPC that confirms signing inputs.
    #[arg(long, env = "SIGNING_RPC_URL", hide_env_values = true)]
    signing_rpc: Option<String>,

    /// A keypair of a signer that the transaction needs. Repeat it for each signer.
    #[arg(long = "keypair", required = true)]
    keypairs: Vec<PathBuf>,

    #[command(flatten)]
    signing: SigningPolicy,

    /// The original request file, obtained separately from a provider's plan.
    #[arg(long)]
    request: Option<PathBuf>,

    /// The held signer whose address book can appear in the review.
    #[arg(long, value_parser = address)]
    reviewer: Option<Address>,

    #[arg(long, default_value = "definitions")]
    root: PathBuf,

    #[command(flatten)]
    compile: CompileArgs,
}

#[derive(clap::Args)]
struct SigningPolicy {
    /// Sends a transaction with an unproved message or uncovered instructions.
    #[arg(long)]
    allow_unverified: bool,

    /// Signs a provider transaction whose guarantees pass only in a local simulation.
    #[arg(long, requires = "request")]
    allow_simulation_only: bool,
}

/// A plan file: the message that the service rendered, the compiled message, and, for a provider's
/// transaction, its signatures and the request that it answers.
struct PlanFile {
    message: String,
    compiled: Vec<u8>,
    presigned: Vec<ProviderSignature>,
    request: Option<Value>,
    /// The plan's whole intents and its flow's, which a private intent's message and a flow's
    /// part render from.
    intents: Vec<Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Assurance {
    Registry(Outcome),
    Simulation(Outcome),
}

impl Assurance {
    fn outcome(self) -> Outcome {
        match self {
            Self::Registry(outcome) => outcome,
            Self::Simulation(_) => Outcome::Findings,
        }
    }

    fn permit(self, policy: &SigningPolicy) -> Result<(), String> {
        match self {
            Self::Simulation(_) if !policy.allow_simulation_only => {
                return Err(
                    "the guarantees pass only in simulation. Pass --allow-simulation-only and --request to send."
                        .into(),
                );
            }
            Self::Registry(_) | Self::Simulation(_) => {}
        }

        match self {
            Self::Registry(Outcome::Findings) | Self::Simulation(Outcome::Findings) if !policy.allow_unverified => {
                Err("the transaction does not prove the plan. Pass --allow-unverified to send it anyway.".into())
            }
            Self::Registry(_) | Self::Simulation(_) => Ok(()),
        }
    }
}

/// The assurance and exact message bytes that the signer reviewed.
struct Reviewed {
    assurance: Assurance,
    message: Vec<u8>,
    presigned: Vec<ProviderSignature>,
}

pub fn verify(args: &VerifyArgs) -> Result<Outcome, String> {
    let client = client(&args.rpc, args.signing_rpc.as_deref());
    let plan = read_plan(&args.plan, &client, &args.compile)?;

    let review = ReviewPolicy { root: &args.root, request: args.request.as_deref(), reviewer: args.reviewer };

    Ok(reviewed(plan, &client, &review)?.assurance.outcome())
}

pub fn send(args: &SendArgs) -> Result<Outcome, String> {
    let client = client(&args.rpc, args.signing_rpc.as_deref());
    let plan = read_plan(&args.plan, &client, &args.compile)?;
    let keypairs = args.keypairs.iter().map(|path| keypair(path)).collect::<Result<Vec<Keypair>, _>>()?;
    let reviewer = reviewing_signer(args.reviewer, &keypairs)?;
    let policy = ReviewPolicy { root: &args.root, request: args.request.as_deref(), reviewer };
    let reviewed = reviewed(plan, &client, &policy)?;
    reviewed.assurance.permit(&args.signing)?;

    let signers: Vec<&Keypair> = keypairs.iter().collect();
    let signature =
        client.send_presigned(&reviewed.message, &signers, &reviewed.presigned).map_err(|error| error.to_string())?;

    println!("sent {signature}");

    Ok(Outcome::Clean)
}

fn client(rpc: &str, signing_rpc: Option<&str>) -> Client {
    match signing_rpc {
        Some(signing_rpc) => Client::new(rpc).with_signing_rpc(signing_rpc),
        None => Client::new(rpc),
    }
}

fn reviewing_signer(reviewer: Option<Address>, keypairs: &[Keypair]) -> Result<Option<Address>, String> {
    let signer = |keypair: &Keypair| Address(keypair.pubkey().to_bytes());

    match (reviewer, keypairs) {
        (Some(reviewer), _) if keypairs.iter().map(signer).all(|key| key != reviewer) => {
            Err("--reviewer must identify a held signer".into())
        }
        (Some(reviewer), _) => Ok(Some(reviewer)),
        (None, [keypair]) => Ok(Some(signer(keypair))),
        (None, _) => Ok(None),
    }
}

struct ReviewPolicy<'a> {
    root: &'a Path,
    request: Option<&'a Path>,
    reviewer: Option<Address>,
}

/// A provider's transaction holds no `begin_intent`, so the signer plans the request again with the
/// transaction as the endpoint's answer, which checks every postcondition in a new simulation.
/// That replan fails unless the request's recipe consumes these exact bytes, so a plan file that
/// claims provider signatures cannot pass off a request that plans without them. Any other
/// transaction proves its message through its `begin_intent`.
fn reviewed(plan: PlanFile, client: &Client, policy: &ReviewPolicy<'_>) -> Result<Reviewed, String> {
    if plan.presigned.is_empty() {
        let known: Vec<&[u8]> = plan.intents.iter().map(Vec::as_slice).collect();
        let book = reviewing_book(&plan, policy.reviewer)?;
        let verified =
            client.inspect_signing_message(&plan.compiled, &known, book.as_ref()).map_err(|error| error.to_string())?;
        let outcome = report(&plan, &verified);

        return Ok(Reviewed { assurance: Assurance::Registry(outcome), message: plan.compiled, presigned: Vec::new() });
    }

    let path = policy.request.ok_or("provider review needs the original request in a separate --request file")?;
    let text = std::fs::read_to_string(path).map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
    let tree = Tree::read(policy.root)?;
    let checked = crate::lint::check(&tree).map_err(|findings| findings.render(crate::output::Format::Human))?;
    let catalog = checked.catalog();
    let text = match crate::prepare::in_base_units(client, catalog, &text)? {
        crate::prepare::BaseUnits::Rewritten(text) => text,
        crate::prepare::BaseUnits::Findings(report) => return Err(report.render("request", &text)),
    };

    let compiled_request = catalog.compile_plan(&text).map_err(|report| report.render("request", &text))?;
    let verified = client
        .verify_provider_transaction(&plan_request(&compiled_request), &plan.compiled, plan.presigned)
        .map_err(|error| error.to_string())?;

    let matches = verified.message() == plan.message;

    println!("{}", verified.message());
    println!("A new simulation of the provider's transaction checks every guarantee. Nothing onchain checks them.");
    println!("{}", if matches { "The message matches the plan." } else { "The message differs from the plan." });

    Ok(Reviewed {
        assurance: Assurance::Simulation(if matches { Outcome::Clean } else { Outcome::Findings }),
        message: verified.signable_message().to_vec(),
        presigned: verified.presigned().to_vec(),
    })
}
fn reviewing_book(plan: &PlanFile, reviewer: Option<Address>) -> Result<Option<Address>, String> {
    let book = json::book(plan.request.as_ref().and_then(|request| request.get("labels")))?;
    let Some(book) = book else { return Ok(None) };
    let reviewer = reviewer.ok_or("this plan uses labels. Select the local signer with --reviewer.")?;
    let wire = WireMessage::parse(&plan.compiled).map_err(|error| error.to_string())?;
    if !wire.signers().contains(&reviewer) {
        return Err("--reviewer must identify a required signer in the transaction".into());
    }

    let own = sdp_intents_registry_client::labels_address(&reviewer, "").map_err(|error| error.to_string())?;
    if book != own {
        return Err("the plan uses another signer's address book".into());
    }

    Ok(Some(own))
}

/// Prints what the transaction proves. A message that differs from the plan's, or an instruction
/// that no segment holds, is a finding.
fn report(plan: &PlanFile, verified: &VerifiedTransaction) -> Outcome {
    let matches = verified.message == plan.message;

    println!("{}", verified.message);
    println!("{}", if matches { "The message matches the plan." } else { "The message differs from the plan." });
    verified.unverified.iter().for_each(|position| println!("instruction {position} is in no segment"));

    match matches && verified.unverified.is_empty() {
        true => Outcome::Clean,
        false => Outcome::Findings,
    }
}

/// The plan at `path`. A plan of instructions alone compiles here, as `compile` says, and the
/// command prints the message so that another verifier can read the same bytes.
fn read_plan(path: &Path, client: &Client, compile: &CompileArgs) -> Result<PlanFile, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
    let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let message = value.get("message").and_then(Value::as_str).ok_or("the plan has no message")?;
    let request = value.get("request").cloned();
    let intents = sdp_intents_client::json::plan_known_intents(&value)?;

    let Some(compiled) = value.pointer("/transaction/messageBytes").and_then(Value::as_str) else {
        let transaction = planned_transaction(&value)?;
        let compiled =
            client.compile(&transaction, compile.version, &compile.lookup_tables).map_err(|error| error.to_string())?;
        println!("messageBytes {}", json::base64(compiled.bytes()));

        return Ok(PlanFile {
            message: message.to_owned(),
            compiled: compiled.bytes().to_vec(),
            presigned: Vec::new(),
            request,
            intents,
        });
    };

    if compile.version != MessageVersion::V1 || !compile.lookup_tables.is_empty() {
        return Err("the plan holds its transaction, so `--version` and `--lookup-table` do not apply".into());
    }

    let compiled = base64::engine::general_purpose::STANDARD.decode(compiled).map_err(|error| error.to_string())?;
    let presigned = presigned_from_json(value.pointer("/transaction/presigned"))?;

    Ok(PlanFile { message: message.to_owned(), compiled, presigned, request, intents })
}

/// The transaction of a plan of instructions alone: the request's fee payer, the plan's
/// instructions, its compute budget, and its priority fee.
fn planned_transaction(plan: &Value) -> Result<Transaction, String> {
    let text =
        |pointer: &str| plan.pointer(pointer).and_then(Value::as_str).ok_or(format!("the plan has no `{pointer}`"));
    let number = |pointer: &str| text(pointer)?.parse::<u64>().map_err(|_| format!("`{pointer}` is not an integer"));
    let limit = |pointer: &str| u32::try_from(number(pointer)?).map_err(|_| format!("`{pointer}` is too large"));
    let instructions = plan
        .get("instructions")
        .and_then(Value::as_array)
        .ok_or("the plan has no transaction and no instructions")?
        .iter()
        .map(remote::instruction)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;

    Ok(Transaction {
        fee_payer: address(text("/request/payers/fee")?)?,
        instructions,
        budget: Budget {
            compute_unit_limit: limit("/computeBudget/unitLimit")?,
            loaded_accounts_data_size_limit: limit("/computeBudget/loadedAccountsDataSizeLimit")?,
            heap_size: limit("/computeBudget/heapSize")?,
        },
        priority_fee_lamports: number("/priorityFeeLamports")?,
    })
}

fn parse_version(text: &str) -> Result<MessageVersion, String> {
    MessageVersion::parse(text).ok_or_else(|| "the version is `legacy`, `0`, or `1`".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_client::Blockhash;
    use sdp_intents_planner::{AccountMeta, Instruction};
    use sdp_intents_spec::AccountRole;

    #[test]
    fn only_a_local_opt_in_permits_simulation_only_signing() {
        let simulation = Assurance::Simulation(Outcome::Clean);
        let mut policy = SigningPolicy { allow_unverified: true, allow_simulation_only: false };

        assert_eq!(simulation.outcome(), Outcome::Findings);
        assert!(simulation.permit(&policy).is_err());
        assert!(Assurance::Registry(Outcome::Clean).permit(&policy).is_ok());

        policy.allow_simulation_only = true;
        assert!(simulation.permit(&policy).is_ok());

        policy.allow_unverified = false;
        assert!(Assurance::Simulation(Outcome::Findings).permit(&policy).is_err());
    }

    #[test]
    fn the_book_must_belong_to_the_reviewing_signer() {
        let reviewer = Address([1; 32]);
        let cosigner = Address([2; 32]);
        let instruction = Instruction {
            program: Address([3; 32]),
            accounts: vec![AccountMeta { address: cosigner, role: AccountRole::ReadonlySigner }],
            data: Vec::new(),
        };
        let transaction = Transaction {
            fee_payer: reviewer,
            instructions: vec![instruction],
            budget: Budget { compute_unit_limit: 20_000, loaded_accounts_data_size_limit: 9_000, heap_size: 65_536 },
            priority_fee_lamports: 0,
        };
        let wire = WireMessage::compile(&transaction, Blockhash::default(), MessageVersion::V1, &[]).unwrap();
        let own_book = sdp_intents_registry_client::labels_address(&reviewer, "").unwrap();
        let other_book = sdp_intents_registry_client::labels_address(&cosigner, "").unwrap();
        let request = |book| Some(serde_json::json!({ "labels": sdp_intents_planner::json::base58(&book) }));
        let mut plan = PlanFile {
            message: String::new(),
            compiled: wire.bytes().to_vec(),
            presigned: Vec::new(),
            request: request(other_book),
            intents: Vec::new(),
        };

        assert!(reviewing_book(&plan, None).is_err());
        assert!(reviewing_book(&plan, Some(reviewer)).is_err());

        plan.request = request(own_book);
        assert_eq!(reviewing_book(&plan, Some(reviewer)), Ok(Some(own_book)));
    }
}
