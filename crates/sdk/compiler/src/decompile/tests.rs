//! Decompiles every definition in `definitions`, and compiles the JSON again.

use std::fs;
use std::path::{Path, PathBuf};

use intents_spec::wire::DocumentIdV1;
use intents_spec::{Address, SpecError};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{decompile_circuit, decompile_implementation, decompile_interface, DecompileError, Organizations};
use crate::program::KEY_ORDER;
use crate::Catalog;

const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions");

struct Definition {
    path: String,
    text: String,
    bytes: Vec<u8>,
    /// The interface of an implementation.
    implements: Option<DocumentIdV1>,
}

struct Tree {
    circuits: Vec<Definition>,
    interfaces: Vec<Definition>,
    implementations: Vec<Definition>,
}

fn publisher(organization: &str) -> Address {
    Address(Sha256::digest(organization.as_bytes()).into())
}

fn organization_names() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(DEFINITIONS)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();

    names.sort();
    names
}

fn organizations() -> Organizations {
    organization_names().into_iter().map(|name| (publisher(&name), name)).collect()
}

fn publishers() -> Catalog {
    organization_names().iter().fold(Catalog::default(), |catalog, name| catalog.with_publisher(name, publisher(name)))
}

struct SourceFile {
    path: String,
    text: String,
}

/// `{organization}/{folder}/{name folders}/{version}.json`, without the index files.
fn files(folder: &str) -> Vec<SourceFile> {
    let mut folders: Vec<PathBuf> = organization_names()
        .iter()
        .map(|organization| Path::new(DEFINITIONS).join(organization).join(folder))
        .collect();
    let mut paths = Vec::new();

    while let Some(folder) = folders.pop() {
        for path in fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().path()) {
            match path.is_dir() {
                true => folders.push(path),
                false => paths.push(path),
            }
        }
    }

    let mut files: Vec<SourceFile> = paths
        .into_iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .filter(|path| path.file_name().is_some_and(|name| name != "index.json"))
        .filter(|path| path.parent().and_then(Path::file_name).is_none_or(|parent| parent != folder))
        .map(|path| {
            let relative = path.strip_prefix(DEFINITIONS).unwrap().to_string_lossy().into_owned();

            SourceFile { path: relative, text: fs::read_to_string(&path).unwrap() }
        })
        .collect();

    files.sort_by(|left, right| left.path.cmp(&right.path));
    files
}

/// The `id` that a definition states.
fn stated_id(text: &str) -> String {
    let value: Value = serde_json::from_str(text).unwrap();

    value["id"].as_str().unwrap().to_owned()
}

fn compile_tree() -> Tree {
    let mut catalog = publishers();
    let circuits = files("circuits")
        .into_iter()
        .map(|SourceFile { path, text }| {
            let bytes = catalog.compile_circuit(&text).unwrap().bytes.clone();

            Definition { path, text, bytes, implements: None }
        })
        .collect();
    // An interface names the read interfaces that fill its inputs, so the reads compile first.
    let (reads, writes): (Vec<SourceFile>, Vec<SourceFile>) =
        files("interfaces").into_iter().partition(|file| file.text.contains(r#""read": true"#));
    let read_ids: Vec<String> = reads.iter().map(|file| format!("\"{}@", stated_id(&file.text))).collect();
    let interfaces = reads
        .into_iter()
        .chain(writes)
        .map(|SourceFile { path, text }| {
            let bytes = catalog.compile_interface(&text).unwrap().bytes.clone();

            Definition { path, text, bytes, implements: None }
        })
        .collect();

    // An implementation binds the implementations of its reads, so each compiles after them.
    let (served_reads, writes): (Vec<SourceFile>, Vec<SourceFile>) = files("implementations")
        .into_iter()
        .partition(|file| read_ids.iter().any(|id| file.text.contains(&format!(r#""implements": {id}"#))));
    let implementations = served_reads
        .into_iter()
        .chain(writes)
        .map(|SourceFile { path, text }| {
            let compiled = catalog.compile_implementation(&text).unwrap();

            Definition { bytes: compiled.bytes.clone(), implements: Some(compiled.implements), path, text }
        })
        .collect();

    Tree { circuits, interfaces, implementations }
}

struct Decompiled<'t> {
    definition: &'t Definition,
    json: Value,
}

impl Tree {
    fn interface_of(&self, implementation: &Definition) -> &[u8] {
        let implements = implementation.implements.unwrap();

        self.interfaces
            .iter()
            .map(|interface| interface.bytes.as_slice())
            .find(|bytes| {
                let id = intents_spec::Interface::parse(bytes).unwrap().id();

                id == &implements
            })
            .unwrap()
    }

    fn decompiled(&self) -> Vec<Decompiled<'_>> {
        let organizations = organizations();
        let circuits = self.circuits.iter().map(|definition| Decompiled {
            definition,
            json: decompile_circuit(&definition.bytes, &organizations).unwrap(),
        });
        let interfaces = self.interfaces.iter().map(|definition| Decompiled {
            definition,
            json: decompile_interface(&definition.bytes, &organizations).unwrap(),
        });

        let implementations = self.implementations.iter().map(|definition| {
            let interface = self.interface_of(definition);

            Decompiled {
                definition,
                json: decompile_implementation(&definition.bytes, interface, &organizations).unwrap(),
            }
        });

        circuits.chain(interfaces).chain(implementations).collect()
    }
}

#[test]
fn every_definition_compiles_back_to_its_bytes() {
    let tree = compile_tree();
    let mut catalog = publishers();

    assert!(!tree.circuits.is_empty() && !tree.interfaces.is_empty() && !tree.implementations.is_empty());

    for Decompiled { definition, json } in tree.decompiled() {
        let text = serde_json::to_string_pretty(&json).unwrap();
        let compiled = match (json.get("kind").and_then(Value::as_str), definition.implements) {
            (Some("circuit"), _) => catalog.compile_circuit(&text).map(|compiled| compiled.bytes.clone()),
            (_, None) => catalog.compile_interface(&text).map(|compiled| compiled.bytes.clone()),
            (_, Some(_)) => catalog.compile_implementation(&text).map(|compiled| compiled.bytes.clone()),
        };

        let bytes = compiled.unwrap_or_else(|report| panic!("{}", report.render(&definition.path, &text)));

        assert!(bytes == definition.bytes, "{} compiles to other bytes:\n{text}", definition.path);

        let keys = json.as_object().unwrap().keys();
        let key_order: Option<Vec<usize>> = keys.map(|key| KEY_ORDER.iter().position(|known| known == key)).collect();
        let ordered = key_order.is_some_and(|order| order.is_sorted());
        assert!(definition.implements.is_none() || ordered, "{} has keys out of KEY_ORDER", definition.path);
    }
}

/// The keys that the compiler drops, removed from a source file.
/// The source in the form that the compiler stores: a static recipe's derived accounts last, and an
/// earlier account named in place of each argument of a derived address that it holds.
fn in_resolve_order(mut source: Value) -> Value {
    let derives = |account: &Value| {
        let names_account = |text: &str| text.starts_with("{accounts.") || text.starts_with("{outputs.");

        account["address"].is_object() || account["address"].as_str().is_some_and(names_account)
    };
    let held = |accounts: &[Value], value: &mut Value| {
        if let Some(account) = accounts.iter().find(|account| value.is_string() && account["address"] == *value) {
            *value = Value::from(format!("{{accounts.{}}}", account["name"].as_str().unwrap()));
        }
    };

    let is_static = source.pointer("/recipe/kind") == Some(&Value::from("static"));
    let Some(accounts) = source.pointer_mut("/recipe/accounts").and_then(Value::as_array_mut) else { return source };

    if is_static {
        let (derived, constant): (Vec<Value>, Vec<Value>) = accounts.drain(..).partition(derives);
        accounts.extend(constant.into_iter().chain(derived));
    }

    for position in 0..accounts.len() {
        let (earlier, rest) = accounts.split_at_mut(position);
        let address = &mut rest[0]["address"];

        for argument in ["/ata/owner", "/ata/mint", "/ata/tokenProgram", "/pda/program"] {
            address.pointer_mut(argument).into_iter().for_each(|value| held(earlier, value));
        }

        let seeds = address.pointer_mut("/pda/seeds").and_then(Value::as_array_mut).into_iter().flatten();
        // A literal seed is bytes, not a reference to an address.
        let reference = |seed: &&mut Value| {
            seed["encoding"] == "address" && seed["value"].as_str().is_some_and(|value| value.starts_with('{'))
        };
        seeds.filter(reference).for_each(|seed| held(earlier, &mut seed["value"]));
    }

    source
}

fn without_dropped_keys(value: &Value, top: bool) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| {
                    key.as_str() != "annotations"
                        && !(top && matches!(key.as_str(), "name" | "index" | "examples" | "unranked" | "baseUnits"))
                })
                .map(|(key, value)| (key.clone(), without_dropped_keys(value, false)))
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.iter().map(|value| without_dropped_keys(value, false)).collect()),
        other @ Value::Null | other @ Value::Bool(_) | other @ Value::Number(_) | other @ Value::String(_) => {
            other.clone()
        }
    }
}

/// Every place where `decompiled` differs from `source`, including the order of keys.
fn differences(pointer: &str, source: &Value, decompiled: &Value) -> Vec<String> {
    match (source, decompiled) {
        (Value::Object(source), Value::Object(decompiled)) => {
            let source_keys: Vec<&String> = source.keys().collect();
            let decompiled_keys: Vec<&String> = decompiled.keys().collect();
            let order = (source_keys != decompiled_keys)
                .then(|| format!("{pointer}: keys {source_keys:?} became {decompiled_keys:?}"));

            let nested = source.iter().filter_map(|(key, value)| Some((key, value, decompiled.get(key)?)));

            order
                .into_iter()
                .chain(
                    nested.flat_map(|(key, source, decompiled)| {
                        differences(&format!("{pointer}/{key}"), source, decompiled)
                    }),
                )
                .collect()
        }
        (Value::Array(source), Value::Array(decompiled)) if source.len() == decompiled.len() => source
            .iter()
            .zip(decompiled)
            .enumerate()
            .flat_map(|(index, (source, decompiled))| differences(&format!("{pointer}/{index}"), source, decompiled))
            .collect(),
        _ if source == decompiled => Vec::new(),
        _ => vec![format!("{pointer}: {source} became {decompiled}")],
    }
}

/// The definitions write the cluster as its genesis hash, and the decompiler writes its name. One
/// account of the definitions writes `signer` before `writable`.
#[test]
fn decompiled_json_differs_from_the_source_only_in_canonical_spellings() {
    let tree = compile_tree();
    let mut found: Vec<String> = tree
        .decompiled()
        .into_iter()
        .flat_map(|Decompiled { definition, json }| {
            let source = in_resolve_order(without_dropped_keys(&serde_json::from_str(&definition.text).unwrap(), true));

            differences("", &source, &json).into_iter().map(|difference| format!("{} {difference}", definition.path))
        })
        .collect();

    found.sort();

    let clusters = tree.implementations.iter().map(|definition| {
        format!("{} /cluster: \"5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d\" became \"mainnet\"", definition.path)
    });

    let flag_order = "chewing.glass/implementations/hastra/prime/vault/withdraw.json /recipe/accounts/1: \
                      keys [\"name\", \"address\", \"signer\", \"writable\"] became [\"name\", \"address\", \"writable\", \"signer\"]";

    let mut expected: Vec<String> = clusters.chain([flag_order.to_owned()]).collect();
    expected.sort();

    assert_eq!(found, expected, "\n{}", found.join("\n"));
}

#[test]
fn an_unknown_publisher_or_another_interface_is_an_error() {
    let tree = compile_tree();
    let implementation = tree.implementations.first().unwrap();
    let interface = tree.interface_of(implementation);
    let other = tree.interfaces.iter().find(|definition| definition.bytes != interface).unwrap();

    assert!(matches!(decompile_interface(interface, &Organizations::new()), Err(DecompileError::UnknownPublisher(_))));
    assert_eq!(
        decompile_implementation(&implementation.bytes, &other.bytes, &organizations()),
        Err(DecompileError::WrongInterface)
    );
}

#[test]
fn bytes_that_do_not_parse_are_an_error() {
    let tree = compile_tree();
    let interface = &tree.interfaces.first().unwrap().bytes;
    let cut = &interface[..interface.len().saturating_sub(1)];

    assert_eq!(decompile_interface(cut, &organizations()), Err(DecompileError::Spec(SpecError::LengthMismatch)));
    assert_eq!(
        decompile_implementation(interface, interface, &organizations()),
        Err(DecompileError::Spec(SpecError::WrongKind))
    );
}

/// A declared account that looks like one the compiler adds stays declared, because its name comes
/// before the instruction literals in the pool.
const DECLARED_PROGRAM: &str = r#"{
  "spec": "intents@1", "kind": "implementation", "id": "chewing.glass/declared-program", "version": "1.0.0",
  "cluster": "mainnet", "implements": "chewing.glass/token.transfer@^1",
  "message": "transfer {inputs.amount} {inputs.mint} to {inputs.to}; memo {inputs.memo}",
  "recipe": {
    "kind": "static",
    "accounts": [
      { "name": "from", "address": "{inputs.from}", "writable": true, "signer": true },
      { "name": "systemProgram", "address": "11111111111111111111111111111111" },
      { "name": "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr", "address": "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr" }
    ],
    "instructions": [
      { "program": "11111111111111111111111111111111", "accounts": ["from"], "data": [{ "value": "02000000", "encoding": "hex" }] },
      { "program": "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr", "accounts": [], "data": [{ "value": "6869", "encoding": "hex" }] }
    ]
  }
}"#;

#[test]
fn keeps_a_declared_account_that_looks_added() {
    let mut catalog = crate::test_support::catalog();
    let interface = catalog.interfaces().next().unwrap().bytes.clone();
    let bytes = catalog.compile_implementation(DECLARED_PROGRAM).unwrap().bytes.clone();
    let organizations = Organizations::from([(crate::test_support::SOLANA_ORG, "chewing.glass".to_owned())]);

    let json = decompile_implementation(&bytes, &interface, &organizations).unwrap();
    let recompiled = catalog.compile_implementation(&json.to_string()).unwrap();

    assert_eq!(json.pointer("/recipe/accounts").and_then(Value::as_array).map(Vec::len), Some(3));
    assert_eq!(recompiled.bytes, bytes);
}

fn element_counts(pointer: &str, value: &Value, counts: &mut Vec<(String, usize)>) {
    match value {
        Value::Array(values) => {
            counts.push((pointer.to_owned(), values.len()));
            values
                .iter()
                .enumerate()
                .for_each(|(index, value)| element_counts(&format!("{pointer}/{index}"), value, counts));
        }
        Value::Object(map) => {
            counts.push((pointer.to_owned(), map.len()));
            map.iter().for_each(|(key, value)| element_counts(&format!("{pointer}/{key}"), value, counts));
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// Each element of a source file is one element of the document, or the compile fails. A compile
/// that dropped an instruction or an account would show as a shorter array.
#[test]
fn decompile_keeps_the_count_of_every_element() {
    let tree = compile_tree();

    for Decompiled { definition, json } in tree.decompiled() {
        let source =
            in_resolve_order(without_dropped_keys(&serde_json::from_str::<Value>(&definition.text).unwrap(), true));
        let (mut source_counts, mut decompiled_counts) = (Vec::new(), Vec::new());
        element_counts("", &source, &mut source_counts);
        element_counts("", &json, &mut decompiled_counts);

        for (pointer, count) in source_counts.iter().filter(|(pointer, _)| !pointer.is_empty()) {
            let decompiled = decompiled_counts.iter().find(|(other, _)| other == pointer).map(|(_, count)| *count);

            if let Some(decompiled) = decompiled {
                assert_eq!(decompiled, *count, "{} {pointer} holds {count} elements in the source", definition.path);
            }
        }

        let arrays =
            source_counts.iter().filter(|(pointer, _)| pointer.ends_with("instructions") || pointer.ends_with("steps"));
        for (pointer, count) in arrays {
            let decompiled = decompiled_counts.iter().find(|(other, _)| other == pointer).map(|(_, count)| *count);
            assert_eq!(decompiled, Some(*count), "{} {pointer}", definition.path);
        }
    }
}

const MULTISIG_QUOTE: &str =
    include_str!("../../../../../definitions/chewing.glass/interfaces/multisig/propose/quote.json");
const SQUADS_QUOTE: &str =
    include_str!("../../../../../definitions/chewing.glass/implementations/squads/v4/propose/quote.json");

/// The Squads quote and its interface, with `expression` as the computed output.
fn squads_quote_with(expression: Value) -> (Catalog, Vec<u8>, Vec<u8>) {
    let mut json: Value = serde_json::from_str(SQUADS_QUOTE).unwrap();
    *json.pointer_mut("/recipe/outputs/transactionIndex").unwrap() = expression;
    let mut catalog = publishers();
    let interface = catalog.compile_interface(MULTISIG_QUOTE).unwrap().bytes.clone();
    let bytes = catalog.compile_implementation(&json.to_string()).unwrap().bytes.clone();

    (catalog, interface, bytes)
}

#[test]
fn an_all_digit_address_in_an_expression_compiles_back_to_its_bytes() {
    let system_program = "11111111111111111111111111111111";
    let (mut catalog, interface, bytes) =
        squads_quote_with(serde_json::json!({ "equals": ["{inputs.multisig}", system_program] }));

    let json = decompile_implementation(&bytes, &interface, &organizations()).unwrap();
    let recompiled = catalog.compile_implementation(&json.to_string()).unwrap();

    assert_eq!(json.pointer("/recipe/outputs/transactionIndex/equals/1"), Some(&Value::from(system_program)));
    assert_eq!(recompiled.bytes, bytes);
}

#[test]
fn an_integer_literal_of_an_address_length_does_not_decompile() {
    let small: u128 = 1_234_567;
    let large = 10u128.pow(31);
    let (_, interface, mut bytes) = squads_quote_with(serde_json::json!({ "add": ["0", small.to_string()] }));
    let at = bytes.windows(16).position(|window| window == small.to_le_bytes()).unwrap();
    bytes[at..at + 16].copy_from_slice(&large.to_le_bytes());

    assert_eq!(
        decompile_implementation(&bytes, &interface, &organizations()),
        Err(DecompileError::Unrepresentable("an integer literal of an address's length"))
    );
}

/// The Token-2022 builder call, run direct, with a result account. An implementation that runs
/// through `execute` decompiles without `runs`, so the definitions keep their text.
#[test]
fn runs_and_the_result_account_compile_back_to_their_bytes() {
    let mut json: Value = serde_json::from_str(crate::test_support::TOKEN_2022_TRANSFER).unwrap();
    let result = serde_json::json!({
        "name": "result",
        "writable": true,
        "result": true,
        "address": { "pda": {
            "program": "Tk22pBzCsdH4AcUTTfqRgUAfNufH5frak16PuJUZxHp",
            "seeds": [
                { "value": "result", "encoding": "utf8" },
                { "value": "{payers.rent}", "encoding": "address" }
            ]
        } }
    });
    json.pointer_mut("/recipe/accounts").and_then(Value::as_array_mut).unwrap().push(result);
    json.as_object_mut().unwrap().insert("runs".to_owned(), Value::from("direct"));

    let mut catalog = crate::test_support::catalog();
    let interface = catalog.interfaces().next().unwrap().bytes.clone();
    let organizations = Organizations::from([(crate::test_support::SOLANA_ORG, "chewing.glass".to_owned())]);
    let bytes = catalog.compile_implementation(&json.to_string()).unwrap().bytes.clone();
    let mut execute_catalog = crate::test_support::catalog();
    let execute =
        execute_catalog.compile_implementation(crate::test_support::TOKEN_2022_TRANSFER).unwrap().bytes.clone();

    let decompiled = decompile_implementation(&bytes, &interface, &organizations).unwrap();
    let recompiled = catalog.compile_implementation(&decompiled.to_string()).unwrap();
    let execute_json = decompile_implementation(&execute, &interface, &organizations).unwrap();

    assert_eq!(decompiled.pointer("/runs"), Some(&Value::from("direct")));
    assert_eq!(decompiled.pointer("/recipe/accounts/5/result"), Some(&Value::Bool(true)));
    assert_eq!(recompiled.bytes, bytes);
    assert_eq!(execute_json.pointer("/runs"), None);
}
