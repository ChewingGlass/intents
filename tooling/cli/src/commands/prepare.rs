//! `intents prepare`: plans a plan request over RPC against the definitions in this repository,
//! and prints the plan as JSON, in the shape of `DESIGN.md`, section 4.1.
//!
//! The documents come from the definitions tree. The service reads them from the registry, and
//! `just e2e` checks that both plan the same message.

use std::path::PathBuf;

use serde_json::Value;

use intents_client::{json, plan_request, Client, ClientError};
use intents_planner::{BoundOutputSearch, BoundOutputStep, Estimates, Payers, PlanError};

use intents_compiler::diagnostic::Report;
use intents_compiler::{
    bound_outputs, decimal_mints, mint_decimals, with_base_units, with_zero_amounts, BoundMint, Catalog, MintAccount,
    MintDecimals, PlanOutput,
};

use crate::args::rpc_url;
use crate::lint::Outcome;
use crate::output::Format;
use crate::tree::Tree;

/// The most account reads that resolving one bound output takes, one for each `read` address level.
const MAX_RESOLVE_ROUNDS: usize = 6;

#[derive(clap::Args)]
pub struct PrepareArgs {
    /// The plan request, as JSON: the payers, then each intent.
    request: PathBuf,

    /// The RPC that the fetches and the simulations use.
    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: String,

    /// The folder that holds `<organization>/<kind>/<name>/<version>.json`.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,
}

/// The request with each stated signer that it leaves out set to the address that the
/// implementation declares. A request that is not JSON stays as it is, so the compile reports where
/// it fails.
fn with_stated_signers(catalog: &Catalog, text: String) -> Result<String, String> {
    let Ok(mut request) = serde_json::from_str::<Value>(&text) else { return Ok(text) };
    let before = request.clone();
    intents_client::set_stated_signers(catalog, &mut request)?;

    Ok(if request == before { text } else { request.to_string() })
}

pub fn run(args: &PrepareArgs) -> Result<Outcome, String> {
    let tree = Tree::read(&args.root)?;
    let compiled = match crate::lint::check(&tree) {
        Ok(checked) => checked,
        Err(findings) => {
            print!("{}", findings.render(Format::Human));
            return Err("the definitions have findings, so no intent can name them".to_owned());
        }
    };

    let text = std::fs::read_to_string(&args.request)
        .map_err(|error| format!("cannot read `{}`: {error}", args.request.display()))?;

    let client = Client::new(&args.rpc);
    let text = match in_base_units(&client, compiled.catalog(), &text)? {
        BaseUnits::Rewritten(text) => text,
        BaseUnits::Findings(report) => {
            eprint!("{}", report.render(&args.request.display().to_string(), &text));
            return Ok(Outcome::Findings);
        }
    };
    let text = with_stated_signers(compiled.catalog(), text)?;

    let request = match compiled.catalog().compile_plan(&text) {
        Ok(request) => request,
        Err(report) => {
            eprint!("{}", report.render(&args.request.display().to_string(), &text));
            return Ok(Outcome::Findings);
        }
    };

    let estimates = Estimates::default();
    let plan_request = plan_request(&request, &estimates);
    let prepared = match request.output {
        PlanOutput::Transaction => client.prepare(&plan_request),
        PlanOutput::Instructions => client.prepare_instructions(&plan_request),
    }
    .map_err(describe)?;

    let request_json: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let plan = serde_json::to_string_pretty(&json::plan(&prepared, request_json)).map_err(|error| error.to_string())?;

    println!("{plan}");

    Ok(Outcome::Clean)
}

/// A request in base units, or what is wrong with its decimal amounts.
pub enum BaseUnits {
    Rewritten(String),
    Findings(Report),
}

/// `text` with each `{ "decimal": … }` amount in the base units of its mint, from one read of the
/// mints. `text` is a plan request. A mint that an implementation binds to an output resolves first.
pub fn in_base_units(client: &Client, catalog: &Catalog, text: &str) -> Result<BaseUnits, String> {
    let request: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let bound = match bound_mints(client, catalog, &request)? {
        Ok(bound) => bound,
        Err(report) => return Ok(BaseUnits::Findings(report)),
    };

    let mints = decimal_mints(&request, catalog, &bound);
    let accounts = match mints.is_empty() {
        true => Vec::new(),
        false => client.accounts(&mints).map_err(|error| error.to_string())?,
    };

    let decimals = mints
        .iter()
        .zip(&accounts)
        .map(|(mint, account)| {
            let account = account.as_ref().map(|account| MintAccount { owner: &account.owner, data: &account.data });

            mint_decimals(mint, account)
                .map(|decimals| MintDecimals { mint: *mint, decimals })
                .ok_or_else(|| format!("{} is not a mint", json::base58(mint)))
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(match with_base_units(&request, catalog, &bound, &decimals) {
        Ok(rewritten) => BaseUnits::Rewritten(rewritten.to_string()),
        Err(report) => BaseUnits::Findings(report),
    })
}

/// The address of each output that a decimal amount takes its mint from, with the amounts at zero.
fn bound_mints(client: &Client, catalog: &Catalog, request: &Value) -> Result<Result<Vec<BoundMint>, Report>, String> {
    let outputs = bound_outputs(request, catalog);

    if outputs.is_empty() {
        return Ok(Ok(Vec::new()));
    }

    let zeroed = with_zero_amounts(request, catalog).to_string();
    let plan = match catalog.compile_plan(&zeroed) {
        Ok(plan) => plan,
        Err(report) => return Ok(Err(report)),
    };

    let payers = Payers { fee: &plan.payers.fee, rent: &plan.payers.rent };

    outputs
        .into_iter()
        .map(|bound| {
            let intent = plan.intents.get(bound.intent).ok_or("a bound output names an intent that the plan lacks")?;
            let documents =
                [intent.interface.bytes.as_slice(), intent.implementation.bytes.as_slice(), intent.bytes.as_slice()];
            let mut search =
                BoundOutputSearch::new(documents, payers, bound.output).map_err(|error| error.to_string())?;

            for _ in 0..MAX_RESOLVE_ROUNDS {
                match search.step().map_err(|error| error.to_string())? {
                    BoundOutputStep::Found(mint) => return Ok(BoundMint { bound, mint }),
                    BoundOutputStep::Missing(missing) => {
                        let fetched = client.accounts(&missing).map_err(|error| error.to_string())?;
                        search.insert_fetched(&missing, fetched);
                    }
                }
            }

            Err(format!("the account of output {} needs more than {MAX_RESOLVE_ROUNDS} reads", bound.output))
        })
        .collect::<Result<Vec<_>, String>>()
        .map(Ok)
}

/// A failed simulation also shows the program logs, which name the instruction and the reason.
fn describe(error: ClientError) -> String {
    match &error {
        ClientError::Plan(PlanError::Simulation { logs, .. }) if !logs.is_empty() => {
            format!("{error}\n\nprogram logs:\n  {}", logs.join("\n  "))
        }
        ClientError::Plan(_)
        | ClientError::Rpc(_)
        | ClientError::Compile(_)
        | ClientError::Decode(_)
        | ClientError::Verify(_)
        | ClientError::MissingSigner(_)
        | ClientError::Remote(_)
        | ClientError::Relay(_)
        | ClientError::Unproven(_) => error.to_string(),
    }
}
