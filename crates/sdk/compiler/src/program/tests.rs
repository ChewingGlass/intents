//! The fixtures of the proof stage. The system, Vector and registry programs are each written fully
//! explicit and in shortcut form, and both must compile to the bytes of today's definition. The
//! IDLs in `fixtures/idl` are subsets of the upstream files: the system and Vector Codama trees
//! after `@codama/upgrade`, Pump's Anchor IDL from `pump-fun/pump-public-docs`, and the registry's
//! own Anchor IDL.

use std::path::Path;

use serde_json::{json, Value};

use super::{resolve_program, IdlTexts, ProgramText};
use crate::catalog::definition_texts;
use crate::diagnostic::Code;
use crate::test_support::publishers;
use crate::{organization_folders, Catalog};

pub(super) const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");

pub(super) fn read(path: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{path}")).unwrap()
}

/// Every interface of every organization, and the read implementations that an implementation binds.
pub(super) fn catalog() -> Catalog {
    let root = format!("{ROOT}/definitions");
    let folders = organization_folders(Path::new(&root));
    let interfaces: Vec<String> =
        folders.iter().flat_map(|folder| definition_texts(&folder.join("compiled/interfaces"))).collect();
    let mut catalog = publishers();
    for _ in 0..3 {
        interfaces.iter().for_each(|text| drop(catalog.compile_interface(text)));
    }

    folders
        .iter()
        .fold(catalog, |catalog, folder| catalog.compile_read_implementations(&folder.join("compiled/implementations")))
}

fn today(path: &str) -> Vec<u8> {
    catalog()
        .compile_implementation(&read(&format!("definitions/solana.org/compiled/implementations/{path}")))
        .unwrap()
        .bytes
        .clone()
}

/// The IDLs of a fixture program file, which names each fixture IDL by its file name.
pub(super) fn fixture_idls(names: &[&str]) -> IdlTexts {
    names.iter().map(|name| ((*name).to_owned(), read(&format!("fixtures/idl/{name}.json")))).collect()
}

fn resolved(program: &str, idl: Option<&str>) -> Vec<Vec<u8>> {
    let compiled =
        catalog().compile_program(&read(&format!("fixtures/programs/{program}.json")), &fixture_idls(idl.as_slice()));

    compiled
        .unwrap_or_else(|report| {
            panic!("{}", report.render(program, &read(&format!("fixtures/programs/{program}.json"))))
        })
        .implementations
        .into_iter()
        .map(|implementation| implementation.bytes)
        .collect()
}

fn assert_both_forms(program: &str, idl: &str, documents: &[&str]) {
    let expected: Vec<Vec<u8>> = documents.iter().map(|path| today(path)).collect();

    assert_eq!(resolved(&format!("{program}.explicit"), None), expected, "{program} explicit");
    assert_eq!(resolved(&format!("{program}.shortcut"), Some(idl)), expected, "{program} shortcut");
}

#[test]
fn system_transfer_compiles_to_todays_bytes() {
    assert_both_forms("system", "system", &["system/token/transfer.json"]);
}

#[test]
fn vector_close_and_close_nonce_compile_to_todays_bytes() {
    assert_both_forms("vector", "vector", &["vector/account/close.json", "vector/account/closeNonce.json"]);
}

#[test]
fn registry_set_definition_pause_authority_and_set_admin_compile_to_todays_bytes() {
    let documents = ["intents/registry/setDefinitionPauseAuthority.json", "intents/registry/setAdmin.json"];

    assert_both_forms("registry", "registry", &documents);
}

fn shortcut(program: &str, edit: impl Fn(&mut Value)) -> Value {
    let mut value: Value = serde_json::from_str(&read(&format!("fixtures/programs/{program}.shortcut.json"))).unwrap();
    edit(&mut value);

    value
}

fn findings(program: &Value, idl: &str) -> Vec<(Code, String)> {
    let text = program.to_string();
    let report =
        resolve_program(ProgramText { text: &text, path: None }, &fixture_idls(&[idl]), &catalog()).unwrap_err();

    report.diagnostics.into_iter().map(|diagnostic| (diagnostic.code, diagnostic.pointer)).collect()
}

#[test]
fn a_key_that_names_nothing_in_the_idl_is_refused_at_that_key() {
    let program = shortcut("registry", |value| {
        value["implementations"]["set_config"]["accounts"] = json!({ "configs": { "writable": false } });
    });

    assert_eq!(
        findings(&program, "registry"),
        [(Code::UnresolvedSlot, "/implementations/set_config/accounts/configs".into())]
    );
}

#[test]
fn a_reference_names_its_idl_and_a_finding_suggests_the_closest_name() {
    let finding = |instruction: &str| {
        let program = shortcut("system", |value| {
            value["implementations"]["transferSol"]["instruction"] = json!(instruction);
        });
        let text = program.to_string();
        let report = resolve_program(ProgramText { text: &text, path: None }, &fixture_idls(&["system"]), &catalog())
            .unwrap_err();

        report.diagnostics.into_iter().map(|diagnostic| (diagnostic.pointer, diagnostic.message)).collect::<Vec<_>>()
    };
    let pointer = "/implementations/transferSol/instruction".to_owned();

    assert_eq!(
        finding("transferSol"),
        [(pointer.clone(), "`transferSol` names no IDL; write the instruction as `system.transferSol`".into())]
    );
    assert_eq!(
        finding("sytem.transferSol"),
        [(
            pointer.clone(),
            "the program file has no IDL `sytem` in `sytem.transferSol`; did you mean `system`?".into()
        )]
    );
    assert_eq!(
        finding("system.transferSoll"),
        [(
            pointer,
            "the IDL `system` has no instruction `system.transferSoll`; did you mean `system.transferSol`?".into()
        )]
    );
}

#[test]
fn an_input_object_declares_an_implementation_input_and_binds_its_slot() {
    let program = shortcut("system", |value| {
        let inputs = &mut value["implementations"]["transferSol"]["inputs"];
        inputs["amount"] = json!({ "slot": "data.amount", "type": "u64", "from": "{reads.quote.outputs.amount}" });
        inputs["note"] = json!({ "type": "string", "optional": true });
    });
    let text = program.to_string();
    let documents =
        resolve_program(ProgramText { text: &text, path: None }, &fixture_idls(&["system"]), &catalog()).unwrap();

    assert_eq!(
        documents[0].value["inputs"],
        json!([
            { "name": "amount", "type": "u64", "from": "{reads.quote.outputs.amount}" },
            { "name": "note", "type": "string", "optional": true }
        ])
    );
    assert_eq!(
        documents[0].value["recipe"]["instructions"][0]["data"][1],
        json!({ "value": "{inputs.amount}", "encoding": "u64le" })
    );
}

#[test]
fn remaining_accounts_on_an_instruction_without_them_are_refused() {
    let program = shortcut("system", |value| {
        value["implementations"]["transferSol"]["remainingAccounts"] = json!(["{inputs.from}"]);
    });

    assert_eq!(
        findings(&program, "system"),
        [(Code::UnresolvedSlot, "/implementations/transferSol/remainingAccounts".into())]
    );
}

#[test]
fn only_an_optional_account_can_be_absent() {
    let program = shortcut("system", |value| {
        value["implementations"]["transferSol"]["inputs"].as_object_mut().unwrap().remove("to");
        value["implementations"]["transferSol"]["accounts"] = json!({ "destination": null });
    });

    assert_eq!(
        findings(&program, "system"),
        [(Code::InvalidValue, "/implementations/transferSol/accounts/destination".into())]
    );
}

#[test]
fn an_account_with_no_default_and_no_input_is_refused() {
    let program = shortcut("system", |value| {
        value["implementations"]["transferSol"]["inputs"].as_object_mut().unwrap().remove("to");
    });

    assert_eq!(
        findings(&program, "system"),
        [(Code::UnresolvedSlot, "/implementations/transferSol/accounts/destination".into())]
    );
}

#[test]
fn the_default_message_is_the_display_text_with_the_bound_inputs() {
    let program = shortcut("system", |value| {
        value["implementations"]["transferSol"].as_object_mut().unwrap().remove("message");
    });
    let text = program.to_string();
    let documents =
        resolve_program(ProgramText { text: &text, path: None }, &fixture_idls(&["system"]), &catalog()).unwrap();

    assert_eq!(documents[0].value["message"], "Transfer {inputs.amount} from {inputs.from} to {inputs.to}");
}

#[test]
fn an_explicit_field_overrides_the_idl() {
    let program = shortcut("registry", |value| {
        value["implementations"]["set_definition_pause_authority"]["accounts"] =
            json!({ "config": { "writable": false } });
    });
    let text = program.to_string();
    let documents =
        resolve_program(ProgramText { text: &text, path: None }, &fixture_idls(&["registry"]), &catalog()).unwrap();
    let account = &documents[0].value["recipe"]["accounts"][0];

    assert_eq!(account, &json!({ "name": "config", "address": account["address"] }));
}

fn file_findings(name: &str) -> Vec<(Code, String, Option<String>)> {
    let path = Path::new(ROOT).join(format!("fixtures/programs/include/{name}.json"));
    let report = catalog().compile_program_file(&path).unwrap_err();
    let file = |diagnostic: &crate::diagnostic::Diagnostic| {
        diagnostic.file().and_then(|file| Some(file.file_name()?.to_str()?.to_owned()))
    };

    report
        .diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.code, diagnostic.pointer.clone(), file(diagnostic)))
        .collect()
}

#[test]
fn entries_split_by_includes_compile_to_the_same_bytes() {
    let path = Path::new(ROOT).join("fixtures/programs/include/program.json");
    let mut split: Vec<Vec<u8>> = catalog()
        .compile_program_file(&path)
        .unwrap()
        .implementations
        .into_iter()
        .map(|compiled| compiled.bytes)
        .collect();
    let mut inline = resolved("registry.shortcut", Some("registry"));
    split.sort();
    inline.sort();

    assert_eq!(split, inline);
}

#[test]
fn a_key_written_twice_names_both_files() {
    let findings = file_findings("duplicate");

    assert_eq!(findings, [(Code::DuplicateName, String::new(), Some("set_config.json".into()))]);
}

#[test]
fn an_include_that_leaves_the_program_directory_or_forms_a_cycle_is_refused() {
    let outside = file_findings("outside");
    let cycle = file_findings("cycle");

    assert_eq!(
        outside,
        [(Code::InvalidValue, "/implementations/set_config/include".into(), Some("outside.json".into()))]
    );
    assert_eq!(cycle, [(Code::InvalidValue, "/include".into(), Some("cycle_b.json".into()))]);
}

#[test]
fn an_idl_path_that_leaves_the_definitions_root_is_refused() {
    let path = Path::new(ROOT).join("definitions/chewing.glass/programs/marinade/program.json");
    let idl_at = |relative: &str| {
        let text = json!({ "idls": { "oreStake": { "path": relative } } }).to_string();
        super::idl_texts(ProgramText { text: &text, path: Some(&path) }).map_err(|report| report.diagnostics)
    };

    assert!(
        idl_at("../../../ore.com/idls/fetched/oreStake/tree.json").is_ok_and(|texts| texts.contains_key("oreStake"))
    );

    let absolute = format!("{ROOT}/definitions/solana.org/idls/fetched/system/tree.json");
    for outside in ["../../../../Cargo.toml", &absolute] {
        let diagnostics = idl_at(outside).unwrap_err();
        assert_eq!(diagnostics[0].pointer, "/idls/oreStake/path");
        assert_eq!(diagnostics[0].message, format!("`{outside}` leaves the definitions root"));
    }
}

#[test]
fn a_finding_of_the_compile_points_into_the_entry() {
    let program = shortcut("system", |value| {
        value["implementations"]["transferSol"]["message"] = json!("Transfer {inputs.nope}");
    });
    let report = catalog().compile_program(&program.to_string(), &fixture_idls(&["system"])).unwrap_err();

    assert!(report.diagnostics.iter().all(|diagnostic| diagnostic.pointer.starts_with("/implementations/transferSol")));
}

#[test]
fn an_entry_without_implements_generates_its_interface() {
    let program = shortcut("registry", |value| {
        value["implementations"] = json!({
            "set_definition_pause_authority": {
                "instruction": "registry.set_definition_pause_authority",
                "message": "set definition pause authority to {inputs.newPauseAuthority} as {inputs.pauseAdmin}",
                "postConditions": [{ "noOtherOutflows": { "from": "{inputs.pauseAdmin}" } }]
            }
        });
    });
    let text = program.to_string();
    let documents =
        resolve_program(ProgramText { text: &text, path: None }, &fixture_idls(&["registry"]), &catalog()).unwrap();
    let compiled = catalog().compile_program(&text, &fixture_idls(&["registry"])).unwrap();

    assert_eq!(documents[0].value["id"], "solana.org/intents.registry.generated.setDefinitionPauseAuthority");
    assert_eq!(
        documents[0].value["inputs"],
        json!([{ "name": "newPauseAuthority", "type": "address" }, { "name": "pauseAdmin", "type": "address", "signer": true }])
    );
    assert_eq!(
        documents[1].value["implements"],
        "solana.org/intents.registry.generated.setDefinitionPauseAuthority@^1"
    );
    assert_eq!((compiled.interfaces.len(), compiled.implementations.len()), (1, 1));
}

#[test]
fn an_implementations_entry_with_a_recipe_compiles_to_todays_bytes() {
    let today_text = read("definitions/solana.org/compiled/implementations/system/token/transfer.json");
    let mut entry: Value = serde_json::from_str(&today_text).unwrap();
    entry.as_object_mut().unwrap().retain(|key, _| !["spec", "kind", "cluster"].contains(&key.as_str()));
    let program = json!({
        "organization": "solana.org",
        "programName": "system",
        "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
        "implementations": { "token.transfer": entry }
    });

    let compiled = catalog().compile_program(&program.to_string(), &IdlTexts::new()).unwrap();

    assert_eq!(compiled.implementations[0].bytes, today("system/token/transfer.json"));
}

fn resolved_entry(key: &str, entry: Value) -> Value {
    let program = json!({
        "organization": "solana.org",
        "programName": "intents",
        "cluster": "mainnet",
        "implementations": { key: entry },
    });
    let text = program.to_string();
    let idls = IdlTexts::from([("registry".to_owned(), read("definitions/solana.org/idls/built/registry/idl.json"))]);
    let documents = resolve_program(ProgramText { text: &text, path: None }, &idls, &Catalog::default());

    documents.unwrap().remove(0).value
}

#[test]
fn a_builder_entry_names_the_variant_and_takes_the_bumps() {
    let document = resolved_entry(
        "registry.deprecate",
        json!({
            "builder": "registry.build_admin_v1",
            "inputs": {
                "authority": "accounts.authority",
                "document": "data.args.change.document",
                "replacement": "data.args.change.replacement",
                "endOfLife": "data.args.change.end_of_life"
            },
            "data": { "args.change": "SetDeprecation", "args.change.deprecated": true },
            "message": "deprecate {inputs.document}"
        }),
    );
    let recipe = &document["recipe"];

    assert_eq!(recipe["kind"], "program");
    assert_eq!(recipe["data"][0], json!({ "value": "9b0feb4c966816b704", "encoding": "hex" }));
    assert_eq!(recipe["data"][2], json!({ "value": "0101", "encoding": "hex" }));
    assert_eq!(recipe["data"].as_array().unwrap().last().unwrap()["value"], "{builder.bumps}");
    assert_eq!(document.get("postConditions"), None);
}

#[test]
fn an_instruction_entry_takes_its_key_as_name_and_invokes_only_its_program() {
    let document = resolved_entry(
        "registry.setAdmin",
        json!({
            "instruction": "registry.set_config",
            "implements": "solana.org/registry.setAdmin@^1",
            "inputs": { "admin": "accounts.admin", "newAdmin": "data.change.admin" },
            "data": { "change.organizations_gated": null },
            "message": "set admin {inputs.newAdmin} as {inputs.admin}"
        }),
    );

    assert_eq!(document["id"], "solana.org/intents.registry.setAdmin");
    assert_eq!(
        document["postConditions"],
        json!([{ "invokesOnly": [document["recipe"]["instructions"][0]["program"]] }])
    );
}

#[test]
fn an_instruction_entry_keeps_its_output_accounts() {
    let document = resolved_entry(
        "registry.setAdmin",
        json!({
            "instruction": "registry.set_config",
            "implements": "solana.org/registry.setAdmin@^1",
            "inputs": { "admin": "accounts.admin", "newAdmin": "data.change.admin" },
            "data": { "change.organizations_gated": null },
            "outputs": { "config": "config" },
            "message": "set admin {inputs.newAdmin} as {inputs.admin}"
        }),
    );

    assert_eq!(document["recipe"]["kind"], "static");
    assert_eq!(document["recipe"]["outputs"], json!({ "config": "config" }));
}

#[test]
fn a_read_names_an_account_field_by_its_idl_path() {
    let idl = super::idl::Idl::parse(&read("definitions/chewing.glass/idls/fetched/pumpFun/upstream.json")).unwrap();
    let name = "pumpFun";
    let field = |path: &str, key: &str| {
        let read = json!({ key: { "account": "{accounts.curve}", "field": path } });
        super::layout::resolve_fields(
            &read,
            &[super::layout::ProgramLayouts { name, program: &idl.program, accounts: &idl.accounts }],
        )
    };

    assert_eq!(
        field("pumpFun.BondingCurve.virtual_token_reserves", "read").unwrap(),
        json!({ "read": { "account": "{accounts.curve}", "owner": idl.program, "offset": "8", "length": "8" } })
    );
    assert_eq!(field("pumpFun.BondingCurve.virtual_token_reserves", "u64").unwrap()["u64"]["offset"], "8");
    assert_eq!(
        field("pumpFun.BondingCurve.virtual_token_reserves", "field").unwrap(),
        json!({ "field": { "account": "{accounts.curve}", "owner": idl.program, "offset": "8" } })
    );
    assert!(field("pumpFun.BondingCurve.nothing", "u64").is_err());
}

#[test]
fn a_field_after_a_fixed_option_has_its_offset() {
    let idl = super::idl::Idl::parse(&read("definitions/solana.org/idls/fetched/token/tree.json")).unwrap();
    let name = "token";
    let read = json!({ "read": { "account": "{accounts.mint}", "field": "token.mint.decimals" } });

    assert_eq!(
        super::layout::resolve_fields(
            &read,
            &[super::layout::ProgramLayouts { name, program: &idl.program, accounts: &idl.accounts }]
        )
        .unwrap(),
        json!({ "read": { "account": "{accounts.mint}", "owner": idl.program, "offset": "44", "length": "1" } })
    );
}

#[test]
fn an_address_read_names_an_account_field_without_a_length() {
    let idl = super::idl::Idl::parse(&read("definitions/chewing.glass/idls/fetched/marinade/idl.json")).unwrap();
    let name = "marinade";
    let account = json!({
        "name": "mint",
        "address": { "read": { "account": "{inputs.pool}", "field": "marinade.State.msol_mint" } }
    });

    assert_eq!(
        super::layout::resolve_fields(
            &account,
            &[super::layout::ProgramLayouts { name, program: &idl.program, accounts: &idl.accounts }]
        )
        .unwrap(),
        json!({
            "name": "mint",
            "address": { "read": { "account": "{inputs.pool}", "owner": idl.program, "offset": "8" } }
        })
    );
}

#[test]
fn a_field_path_names_an_element_of_a_fixed_array() {
    let idl = super::idl::Idl::parse(&read("definitions/chewing.glass/idls/fetched/pumpFun/upstream.json")).unwrap();
    let name = "pumpFun";
    let field = |path: &str| {
        let read = json!({ "address": { "read": { "account": "{accounts.global}", "field": path } } });
        super::layout::resolve_fields(
            &read,
            &[super::layout::ProgramLayouts { name, program: &idl.program, accounts: &idl.accounts }],
        )
    };

    assert_eq!(field("pumpFun.Global.buyback_fee_recipients.0").unwrap()["address"]["read"]["offset"], "741");
    assert_eq!(field("pumpFun.Global.buyback_fee_recipients.1").unwrap()["address"]["read"]["offset"], "773");
    assert!(field("pumpFun.Global.buyback_fee_recipients.8").is_err());
}
