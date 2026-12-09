//! `sdp_intents_check_call::relay_payer` states where each relay instruction takes the
//! transaction's payer, for the Kora gateway, a relayer's wallet and the verifier module. Each
//! program states it in its `Accounts` structs. This test reads both programs' sources and fails
//! when the two disagree, as they did when `register` took a payer that the table did not name.

use std::path::{Path, PathBuf};

use sdp_intents_check_call::bunker::execute_accounts::UNPAID_CHECK;
use sdp_intents_check_call::bunker::BUNKER_PROGRAM;
use sdp_intents_check_call::relay_payer::{
    PayerSlot, PAYER_SLOTS, PRIVATE_EARN, RELAY_SHAPES, SHIELD_DEPOSITOR_FROM_END,
};
use sdp_intents_spec::Address;

type Tested<T = ()> = Result<T, String>;

/// One account of an `Accounts` struct: whether it is a `Signer` that the instruction writes.
#[derive(Debug, PartialEq, Eq)]
struct Field {
    name: String,
    writable_signer: bool,
}

/// A program's sources, read once.
struct Program {
    address: Address,
    lib: String,
    sources: Vec<String>,
}

impl Program {
    fn read(address: Address, dir: &str) -> Tested<Self> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
        let sources = rust_files(&src)?.iter().map(read).collect::<Tested<Vec<_>>>()?;

        Ok(Self { address, lib: read(&src.join("lib.rs"))?, sources })
    }

    /// The `Accounts` struct of the handler `instruction` in `lib.rs`.
    fn accounts_of(&self, instruction: &str) -> Tested<Vec<Field>> {
        let handler = format!("pub fn {instruction}(");
        let name = self
            .lib
            .split(&handler)
            .nth(1)
            .and_then(|rest| rest.split_once("Context<"))
            .and_then(|(_, rest)| rest.split('>').next())
            .ok_or_else(|| format!("no handler `{instruction}`"))?;
        let header = format!("pub struct {name} {{\n");
        let body = self
            .sources
            .iter()
            .find_map(|source| source.split(&header).nth(1)?.split("\n}").next())
            .ok_or_else(|| format!("no `Accounts` struct `{name}`"))?;

        Ok(fields(body))
    }
}

fn read(path: &PathBuf) -> Tested<String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn rust_files(dir: &Path) -> Tested<Vec<PathBuf>> {
    let entries = std::fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;

    entries.into_iter().try_fold(Vec::new(), |mut files, entry| {
        let path = entry.map_err(|error| error.to_string())?.path();
        match path.is_dir() {
            true => files.extend(rust_files(&path)?),
            false if path.extension().is_some_and(|extension| extension == "rs") => files.push(path),
            false => {}
        }

        Ok(files)
    })
}

/// The fields of a struct body in order. A field's attributes are every line since the field before.
fn fields(body: &str) -> Vec<Field> {
    let mut attributes = String::new();

    body.lines().map(str::trim).filter(|line| !line.starts_with("//")).fold(Vec::new(), |mut fields, line| {
        match line.strip_prefix("pub ").and_then(|field| field.split_once(':')) {
            Some((name, kind)) => {
                let writes = attributes
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|word| word == "mut" || word == "init");
                let writable_signer = writes && kind.trim().starts_with("Signer");
                fields.push(Field { name: name.to_owned(), writable_signer });
                attributes.clear();
            }
            None => attributes.push_str(line),
        }

        fields
    })
}

/// The declared positions of the payer that the table names, and the count of declared accounts
/// that it puts the pool's accounts after.
struct Stated {
    declared: Vec<usize>,
    pool_after: Vec<usize>,
}

fn stated(program: &Address, instruction: &str) -> Stated {
    let slots = PAYER_SLOTS
        .iter()
        .find(|entry| entry.program == *program && entry.instruction == instruction)
        .map(|entry| entry.slots);
    let slots = slots.unwrap_or_default();

    Stated {
        declared: slots
            .iter()
            .filter_map(|slot| match slot {
                PayerSlot::Declared(at) => Some(*at),
                PayerSlot::PoolPayer { .. } | PayerSlot::CheckPayer { .. } => None,
            })
            .collect(),
        pool_after: slots
            .iter()
            .filter_map(|slot| match slot {
                PayerSlot::PoolPayer { declared } | PayerSlot::CheckPayer { declared } => Some(*declared),
                PayerSlot::Declared(_) => None,
            })
            .collect(),
    }
}

/// Each relayed instruction takes the payer at exactly the declared accounts that its program
/// writes and signs, and the table puts the pool's accounts right after its declared accounts.
#[test]
fn the_payer_slots_are_the_programs_payers() -> Tested {
    let programs = [Program::read(BUNKER_PROGRAM, "../bunker/src")?, Program::read(PRIVATE_EARN, "src")?];
    let relayed = RELAY_SHAPES
        .iter()
        .flat_map(|shape| shape.steps.iter().flat_map(|names| names.iter()).map(|name| (shape.program, *name)));
    let mut checked = Vec::new();

    for (address, instruction) in relayed {
        let program = programs.iter().find(|program| program.address == address).ok_or("a shape of another program")?;
        let fields = program.accounts_of(instruction)?;
        let payers: Vec<usize> =
            fields.iter().enumerate().filter(|(_, field)| field.writable_signer).map(|(at, _)| at).collect();
        let stated = stated(&address, instruction);

        assert_eq!(stated.declared, payers, "the declared payers of `{instruction}`: {fields:?}");
        for declared in &stated.pool_after {
            assert_eq!(*declared, fields.len(), "the declared accounts of `{instruction}`");
        }

        if address == BUNKER_PROGRAM && instruction == "execute" {
            assert_eq!(UNPAID_CHECK, fields.len(), "the declared accounts of the bunker's `execute`");
        }

        checked.push((address, instruction));
    }

    for entry in &PAYER_SLOTS {
        let listed = checked.contains(&(entry.program, entry.instruction));
        assert!(listed, "`{}` has payer slots but is no relay instruction", entry.instruction);
    }

    Ok(())
}

/// A relayer's wallet admits a shield that only its depositor co-signs, at the position that the
/// ring program reads the depositor from.
#[test]
fn the_shield_depositor_is_where_the_ring_program_reads_it() -> Tested {
    let source = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/pool_cpi.rs"))?;
    let read_at = format!("let position = pool.len().checked_sub({SHIELD_DEPOSITOR_FROM_END})");

    assert!(source.contains(&read_at), "`ShieldDepositor::from_leg` reads the depositor elsewhere");

    Ok(())
}

/// The parse finds a payer that a struct writes and signs, and no other signer.
#[test]
fn the_parse_finds_the_writable_signers() {
    let body = "    #[account(mut)]\n    pub payer: Signer,\n    pub create_key: Signer,\n    /// A doc.\n    #[account(\n        mut, seeds = [b\"x\"], bump)]\n    pub book: UncheckedAccount,";
    let names: Vec<(String, bool)> =
        fields(body).into_iter().map(|field| (field.name, field.writable_signer)).collect();

    assert_eq!(names, [("payer".to_owned(), true), ("create_key".to_owned(), false), ("book".to_owned(), false)]);
}
