//! `intents prepare`: plans a plan request over RPC against the definitions in this repository,
//! and prints the plan as JSON, in the shape of `DESIGN.md`, section 4.1.
//!
//! The documents come from the definitions tree. The service reads them from the registry, and
//! `just e2e` checks that both plan the same message.

use std::path::PathBuf;

use serde_json::Value;

use intents_client::{json, plan_request, Client, ClientError};
use intents_planner::{AccountMap, BaseUnitError, BaseUnitStep, BaseUnits, Estimates, PlanError};

use intents_compiler::diagnostic::Report;
use intents_compiler::{Catalog, PlanOutput};

use crate::args::rpc_url;
use crate::lint::Outcome;
use crate::output::Format;
use crate::tree::Tree;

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
        BaseUnitRequest::Rewritten(text) => text,
        BaseUnitRequest::Findings { report, source } => {
            eprint!("{}", report.render(&args.request.display().to_string(), &source));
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

/// A request in base units, or what is wrong with its decimal amounts. The pointers of `report`
/// name `source`.
pub enum BaseUnitRequest {
    Rewritten(String),
    Findings { report: Report, source: String },
}

/// `text` with each `{ "decimal": … }` amount in the base units of its mint. `text` is a plan
/// request. A mint that an implementation binds to an output resolves first.
pub fn in_base_units(client: &Client, catalog: &Catalog, text: &str) -> Result<BaseUnitRequest, String> {
    let request: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut rewrite = BaseUnits::new(catalog, &request, None);
    let mut accounts = AccountMap::default();

    loop {
        match rewrite.next(&accounts) {
            Ok(BaseUnitStep::Fetch(addresses)) => {
                let fetched = client.accounts(&addresses).map_err(|error| error.to_string())?;
                accounts.insert_fetched(&addresses, fetched);
            }
            Ok(BaseUnitStep::Done(rewritten)) => return Ok(BaseUnitRequest::Rewritten(rewritten.to_string())),
            Err(BaseUnitError::Findings { report, source }) => return Ok(BaseUnitRequest::Findings { report, source }),
            Err(error) => return Err(error.render("the request")),
        }
    }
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
