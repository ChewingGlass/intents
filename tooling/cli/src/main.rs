//! The `intents` command line. `packages/intents/DESIGN.md`, section 4.13, gives the
//! commands. `lint` checks the definitions, `plan` and `apply` publish them to the registry,
//! `prepare` plans intents over RPC, and `verify` and `send` act as the plan's signer.

mod acting;
mod args;
mod commands;
mod definitions;
mod error;
mod publishing;
use commands::{
    compile, config, drift, lint, minimum_version_age, multisig, prepare, program, registry, scope_defaults, sign,
};
use definitions::{
    bounds, called_programs, indexes, labels, layouts, retired, review, round_trip, settings, snapshots, sources, tree,
    ux_baseline,
};
use publishing as sync;
mod output;
mod proposing;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::lint::{LintArgs, Outcome};
use crate::multisig::MultisigCreateArgs;
use crate::prepare::PrepareArgs;
use crate::registry::SyncArgs;
use crate::sign::{SendArgs, VerifyArgs};

#[derive(Parser)]
#[command(name = "intents", version, about = "Lints and publishes intent definitions, and plans intents")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Checks every definition, and exits with an error on a finding.
    Lint(LintArgs),
    /// Writes the snapshots and the version lock that the program and interface files resolve to.
    Compile(compile::CompileArgs),
    /// Prints the staged landing of the documents that changed since a deployed release.
    Landing(compile::LandingArgs),
    /// Writes a program file from an IDL, or adds an entry for each instruction that has none.
    Init(program::InitArgs),
    /// Prints each resolved document of a program file, with the origin of each value.
    Explain(program::ExplainArgs),
    /// Warns about each program file that its program's current onchain IDL would change.
    Drift(drift::DriftArgs),
    /// Prints the steps that make the registry hold the definitions.
    Plan(SyncArgs),
    /// Sends the steps that make the registry hold the definitions.
    Apply(SyncArgs),
    /// Plans a plan request over RPC against the definitions, and prints the plan as JSON.
    Prepare(PrepareArgs),
    /// Renders a plan's message from its transaction and the registry, as its signer does.
    Verify(VerifyArgs),
    /// Verifies a plan, then signs and sends its transaction.
    Send(SendArgs),
    /// Creates a multisig through the `multisig.create` interface, for `apply --multisig`.
    MultisigCreate(MultisigCreateArgs),
    /// Creates the registry config, signed by the program's upgrade authority. Organizations start gated.
    InitRegistry(config::InitArgs),
    /// Lets only the admin create organizations (`on`), or anyone (`off`).
    SetOrganizationsGated(config::GateArgs),
    /// Moves the registry admin.
    SetRegistryAdmin(config::SetAdminArgs),
    /// Writes the scope defaults of a cluster, which the own scope of each new Vector wallet copies.
    SetScopeDefaults(scope_defaults::ScopeDefaultsArgs),
    /// Sets how many slots a scope waits before its wallets use a new version or builder deploy.
    SetMinimumVersionAge(minimum_version_age::MinimumVersionAgeArgs),
}

/// Exits 1 on a finding, and 2 when the command cannot run, as `clap` does for a bad argument.
fn main() -> ExitCode {
    let outcome = match Cli::parse().command {
        Command::Lint(args) => lint::run(&args),
        Command::Compile(args) => compile::run(&args),
        Command::Landing(args) => compile::print_landing(&args),
        Command::Init(args) => program::init(&args),
        Command::Explain(args) => program::explain(&args),
        Command::Drift(args) => drift::run(&args),
        Command::Plan(args) => registry::plan(&args),
        Command::Apply(args) => registry::apply(&args),
        Command::Prepare(args) => prepare::run(&args),
        Command::Verify(args) => sign::verify(&args),
        Command::Send(args) => sign::send(&args),
        Command::MultisigCreate(args) => multisig::run(&args),
        Command::InitRegistry(args) => config::init(&args),
        Command::SetOrganizationsGated(args) => config::set_gate(&args),
        Command::SetRegistryAdmin(args) => config::set_admin(&args),
        Command::SetScopeDefaults(args) => scope_defaults::run(&args),
        Command::SetMinimumVersionAge(args) => minimum_version_age::run(&args),
    };

    match outcome {
        Ok(Outcome::Clean) => ExitCode::SUCCESS,
        Ok(Outcome::Findings) => ExitCode::from(1),
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}
