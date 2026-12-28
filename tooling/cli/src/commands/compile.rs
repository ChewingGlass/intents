//! `intents compile`: resolves every program file and interface group file, computes the version of
//! each document that changed, and writes the snapshots and `versions.lock.json` of each
//! organization. `--check` writes nothing and fails when a snapshot or a lock is not current.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use intents_spec::Address;

use crate::args::{address, rpc_url};
use crate::commands::drift::metadata_address;
use crate::error::CliError;
use crate::publishing::proposal::{LandingVault, ProgramUpgrade, StoredFormat};
use crate::publishing::PublishPlan;
use crate::registry::read_accounts;

use intents_compiler::{stubs, Catalog};

use crate::lint::{compile_tree, FileReport, Outcome};
use crate::output::{self, Format};
use crate::publishing::landing::{landing, Change, DeployedLock, DeployedRelease};
use crate::snapshots::{lock_of, next_versions, resolved, stale_reports};
use crate::sources::{lock_text, LOCK_FILE};
use crate::tree::Tree;

#[derive(clap::Args)]
pub struct CompileArgs {
    /// The folder that holds `<organization>/programs/` and `<organization>/interfaces/`.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,

    /// Compares the snapshots and the locks with the sources, and writes nothing.
    #[arg(long)]
    check: bool,
}

#[derive(clap::Args)]
pub struct LandingArgs {
    /// The folder that holds the definitions of the release.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,

    /// The `versions.lock.json` of each organization that lands, from the deployed release. It
    /// holds the heads that the registry serves. Repeat it for several organizations. The landing
    /// plans only the documents of these organizations.
    #[arg(long, required = true)]
    from: Vec<PathBuf>,

    #[command(flatten)]
    proposals: ProposalArgs,
}

/// The multisig whose vault is the registry authority. With `--multisig`, the landing also prints
/// the buffer writes and the vault transaction of each phase.
#[derive(clap::Args)]
pub struct ProposalArgs {
    #[arg(long, value_parser = address)]
    multisig: Option<Address>,

    /// The member who proposes and pays each vault transaction's rent.
    #[arg(long, value_parser = address, requires = "multisig")]
    member: Option<Address>,

    /// The multisig's next transaction index, which the stage takes.
    #[arg(long, requires = "multisig")]
    index: Option<u64>,

    /// The key that writes the document buffers. The member by default.
    #[arg(long, value_parser = address, requires = "multisig")]
    writer: Option<Address>,

    /// The upgraded program, the buffer that holds its new build, and the Program Metadata buffer
    /// that holds its new IDL, for the flip.
    #[arg(long, value_parser = address, requires_all = ["program_buffer", "idl_buffer"])]
    program: Option<Address>,

    #[arg(long, value_parser = address, requires = "program")]
    program_buffer: Option<Address>,

    #[arg(long, value_parser = address, requires = "program")]
    idl_buffer: Option<Address>,

    /// The cluster whose registry and IDL account the proposals read.
    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: Option<String>,
}

/// Prints the staged landing of the documents that changed since the deployed release (design 4.4).
pub fn print_landing(args: &LandingArgs) -> Result<Outcome, CliError> {
    let tree = Tree::read(&args.root)?;
    let catalog = compile_tree(&tree).catalog;
    let locks = args
        .from
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
            Ok(DeployedLock { path: path.clone(), text })
        })
        .collect::<Result<Vec<_>, CliError>>()?;
    let changes = landing_changes(&tree, &catalog, &DeployedRelease::read(&locks)?);

    let staged = landing(&changes);
    let printed = match &args.proposals.multisig {
        Some(multisig) => {
            json!({ "landing": staged, "proposals": proposals(&args.proposals, *multisig, &catalog, &changes)? })
        }
        None => staged,
    };

    println!("{}", serde_json::to_string_pretty(&printed).unwrap_or_default());
    Ok(Outcome::Clean)
}

/// Each document of a landing organization whose bytes differ from the deployed release.
fn landing_changes(tree: &Tree, catalog: &Catalog, deployed: &DeployedRelease) -> Vec<Change> {
    let current = lock_of(tree, catalog);

    resolved(tree)
        .iter()
        .filter(|document| deployed.lands(&document.id))
        .filter_map(|document| {
            let organization = document.id.split('/').next()?;
            let head = current.get(organization)?.get(&document.id)?;
            let old = deployed.heads.get(&document.id);
            let interface = serde_json::from_str::<Value>(&document.definition.text)
                .ok()
                .and_then(|value| Some(value.get("implements")?.as_str()?.split('@').next()?.to_owned()));

            (old.map(|old| &old.sha256) != Some(&head.sha256)).then(|| Change {
                id: document.id.clone(),
                head: old.map(|old| old.version.clone()),
                next: head.version.clone(),
                interface,
            })
        })
        .collect()
}

/// The proposals read the registry, so that each publish names the live versions beside it, and
/// skips a version that the registry holds.
fn proposals(args: &ProposalArgs, multisig: Address, catalog: &Catalog, changes: &[Change]) -> Result<Value, CliError> {
    let member = args.member.ok_or("--multisig needs --member")?;
    let rpc = args.rpc.as_deref().ok_or("--multisig reads the registry: pass --rpc or set RPC_URL")?;
    let client = intents_client::Client::new(rpc);
    let mut accounts = read_accounts(&client, PublishPlan::addresses(catalog)?)?;
    accounts.extend(read_accounts(&client, PublishPlan::neighbour_addresses(catalog, &accounts)?)?);

    let sync = PublishPlan {
        catalog,
        organizations: &[],
        retired: &[],
        indexes: &[],
        lists: &[],
        accounts: &accounts,
        writer: args.writer.unwrap_or(member),
        authority: intents_squads::vault_address(&multisig)?,
        organization: None,
    };
    let upgrade = program_upgrade(args, &client)?;
    let vault = LandingVault { multisig, member, first_index: args.index.unwrap_or(0), upgrade };

    Ok(sync.landing_proposals(changes, &vault)?.json())
}

/// The upgrade of `--program`, which keeps the stored format of its canonical IDL account.
fn program_upgrade(args: &ProposalArgs, client: &intents_client::Client) -> Result<Option<ProgramUpgrade>, CliError> {
    let (Some(program), Some(buffer), Some(idl_buffer)) = (args.program, args.program_buffer, args.idl_buffer) else {
        return Ok(None);
    };

    let metadata = metadata_address(&program)?;
    let account = read_accounts(client, vec![metadata])?.remove(&metadata).ok_or(
        "the program has no canonical Program Metadata IDL account. A first release creates it before the landing",
    )?;
    let idl_format = StoredFormat::read(&program, &account.data)?;

    Ok(Some(ProgramUpgrade { program, buffer, idl_buffer, idl_format }))
}

pub fn run(args: &CompileArgs) -> Result<Outcome, CliError> {
    let tree = Tree::read(&args.root)?;
    let compiled = compile_tree(&tree);
    let sources = tree.source_reports.iter().map(|source| FileReport {
        path: &source.path,
        text: &source.text,
        report: source.report.clone(),
    });
    let errors: Vec<FileReport<'_>> = compiled.reports.into_iter().chain(sources).collect();

    if !errors.is_empty() {
        print!("{}", output::render(Format::Human, &errors, &[]));
        return Ok(Outcome::Findings);
    }

    missing_entries(&tree)?.iter().for_each(|warning| eprintln!("warning: {warning}"));
    let changes = next_versions(&tree, &compiled.catalog)?;

    if args.check {
        let stale = stale_reports(&tree, &compiled.catalog);
        print!("{}", output::render(Format::Human, &stale, &[]));
        changes
            .iter()
            .for_each(|change| eprintln!("`{}` takes version {}; run `intents compile`", change.id, change.version));

        return Ok(if stale.is_empty() && changes.is_empty() { Outcome::Clean } else { Outcome::Findings });
    }

    if !changes.is_empty() {
        let mut locks = tree.sources.locks.clone();
        for change in &changes {
            let organization = change.id.split('/').next().unwrap_or_default();
            if let Some(head) = locks.get_mut(organization).and_then(|lock| lock.get_mut(&change.id)) {
                head.version = change.version.clone();
            }
        }

        // The bumped versions resolve into the documents only when the tree is read again.
        write_locks(&args.root, &locks)?;
        let tree = Tree::read(&args.root)?;
        return write_tree(&args.root, &tree, &compile_tree(&tree).catalog);
    }

    write_tree(&args.root, &tree, &compiled.catalog)
}

fn write_tree(root: &Path, tree: &Tree, catalog: &Catalog) -> Result<Outcome, CliError> {
    write_snapshots(tree)?;
    write_locks(root, &lock_of(tree, catalog))?;
    eprintln!("compiled {} documents", resolved(tree).len());

    Ok(Outcome::Clean)
}

fn write_snapshots(tree: &Tree) -> Result<(), CliError> {
    let documents = resolved(tree);
    let orphans = tree
        .snapshots
        .iter()
        .filter(|snapshot| !documents.iter().any(|document| document.definition.path == snapshot.path));

    for snapshot in orphans {
        std::fs::remove_file(&snapshot.path)
            .map_err(|error| format!("cannot remove `{}`: {error}", snapshot.path.display()))?;
    }

    let current = |document: &&crate::snapshots::Resolved<'_>| {
        tree.snapshots
            .iter()
            .any(|snapshot| snapshot.path == document.definition.path && snapshot.text == document.definition.text)
    };

    documents.iter().filter(|document| !current(document)).try_for_each(|document| {
        let path = &document.definition.path;
        path.parent().map(std::fs::create_dir_all).transpose()?;
        std::fs::write(path, &document.definition.text)
            .map_err(|error| format!("cannot write `{}`: {error}", path.display()).into())
    })
}

fn write_locks(root: &Path, locks: &std::collections::BTreeMap<String, crate::sources::Lock>) -> Result<(), CliError> {
    locks.iter().try_for_each(|(organization, lock)| {
        let path = root.join(organization).join(LOCK_FILE);
        std::fs::write(&path, lock_text(lock)?)
            .map_err(|error| format!("cannot write `{}`: {error}", path.display()).into())
    })
}

/// A warning for each IDL instruction that its program file has no entry for.
fn missing_entries(tree: &Tree) -> Result<Vec<String>, CliError> {
    let entries = tree.sources.programs.iter().map(|path| {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let value: Value = serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new("."));
        let idl = value
            .pointer("/idl/path")
            .and_then(Value::as_str)
            .and_then(|idl| std::fs::read_to_string(base.join(idl)).ok());
        let instructions = value.get("instructions").cloned().unwrap_or_default();
        let directory = instructions.get("include").and_then(Value::as_str).map(|folder| base.join(folder));
        let has_entry = |name: &str| {
            instructions.get(name).is_some()
                || directory.as_ref().is_some_and(|folder| folder.join(format!("{name}.json")).exists())
        };
        let names = idl.and_then(|idl| stubs(&idl).ok()).map(|generated| generated.stubs).unwrap_or_default();

        let missing = names.into_iter().filter(|stub| !has_entry(&stub.instruction)).map(|stub| {
            format!("{}: `{}` has no entry; run `intents init` to add a stub", path.display(), stub.instruction)
        });

        Ok(missing.collect::<Vec<_>>())
    });

    Ok(entries.collect::<Result<Vec<_>, CliError>>()?.concat())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{landing_changes, DeployedLock, DeployedRelease};
    use crate::lint::compile_tree;
    use crate::tree::Tree;

    #[test]
    fn a_landing_plans_only_the_documents_of_the_organizations_that_land() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../definitions");
        let tree = Tree::read(&root).unwrap();
        let catalog = compile_tree(&tree).catalog;
        let path = root.join("solana.org/versions.lock.json");
        let current = std::fs::read_to_string(&path).unwrap();
        let without_transfer = {
            let mut lock: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&current).unwrap();
            lock.remove("solana.org/splToken.transfer");
            serde_json::Value::Object(lock).to_string()
        };
        let planned = |text: String| {
            let release = DeployedRelease::read(&[DeployedLock { path: path.clone(), text }]).unwrap();
            landing_changes(&tree, &catalog, &release).into_iter().map(|change| change.id).collect::<Vec<_>>()
        };

        assert_eq!(planned(current), Vec::<String>::new());
        assert_eq!(planned(without_transfer), ["solana.org/splToken.transfer"]);
    }
}
