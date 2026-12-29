//! The names of IDL accounts that a document can hold in place of bytes: a PDA of an instruction
//! account, an account type, an authority field, and a field read of another IDL of the file.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::layout::{resolve_fields, ProgramLayouts};
use super::tests::read;
use super::{resolve_program, IdlTexts, ProgramText};
use crate::Catalog;

const PUMP: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";
const SQUADS: &str = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";

/// The recipe accounts of an explicit entry, resolved with Pump as the main IDL and Squads as `squads`.
fn resolved_accounts(accounts: Value) -> Result<Value, String> {
    let program = json!({
        "organization": "solana.org",
        "programName": "test",
        "cluster": "mainnet",
        "implementations": { "test": { "recipe": { "kind": "static", "accounts": accounts, "instructions": [] } } },
    });
    let text = program.to_string();
    let idls = IdlTexts {
        main: Some(read("definitions/chewing.glass/programs/pumpFun/upstream.json")),
        named: BTreeMap::from([("squads".to_owned(), read("definitions/solana.org/programs/squads/idl.json"))]),
    };
    let documents = resolve_program(ProgramText { text: &text, path: None }, &idls, &Catalog::default());

    documents
        .map(|mut documents| documents.remove(0).value["recipe"]["accounts"].clone())
        .map_err(|report| report.diagnostics.iter().map(|diagnostic| diagnostic.message.clone()).collect())
}

#[test]
fn a_pda_reference_takes_the_program_and_the_constant_seeds_from_the_idl() {
    let reference = json!({ "instruction": "buy", "account": "bonding_curve", "seeds": { "mint": "{inputs.mint}" } });
    let accounts = resolved_accounts(json!([{ "name": "curve", "address": { "pda": reference } }])).unwrap();

    assert_eq!(
        accounts[0]["address"],
        json!({ "pda": { "program": PUMP, "seeds": [
            { "value": "bonding-curve", "encoding": "utf8" },
            { "value": "{inputs.mint}", "encoding": "address" }
        ] } })
    );
}

#[test]
fn a_pda_reference_names_a_pda_of_a_codama_tree() {
    let program = json!({
        "organization": "solana.org",
        "programName": "test",
        "cluster": "mainnet",
        "implementations": { "test": { "recipe": { "kind": "static", "instructions": [], "accounts": [{
            "name": "metadata",
            "address": { "pda": { "name": "canonical", "seeds": {
                "program": "{inputs.program}",
                "seed": { "value": "69646c00000000000000000000000000", "encoding": "hex" }
            } } }
        }] } } },
    });
    let text = program.to_string();
    let idls = IdlTexts::main(Some(&read("definitions/solana.org/programs/pmp/tree.json")));
    let documents = resolve_program(ProgramText { text: &text, path: None }, &idls, &Catalog::default()).unwrap();

    assert_eq!(
        documents[0].value["recipe"]["accounts"][0]["address"]["pda"]["seeds"],
        json!([
            { "value": "{inputs.program}", "encoding": "address" },
            { "value": "69646c00000000000000000000000000", "encoding": "hex" }
        ])
    );
}

#[test]
fn a_pda_reference_names_each_seed_once() {
    let address = |seeds: Value| {
        json!([{ "name": "curve", "address": { "pda": {
        "instruction": "buy", "account": "bonding_curve", "seeds": seeds
    } } }])
    };

    assert!(resolved_accounts(address(json!({}))).unwrap_err().contains("needs the seed `mint`"));
    assert!(resolved_accounts(address(json!({ "mint": "{inputs.mint}", "user": "{inputs.user}" })))
        .unwrap_err()
        .contains("has no seed `user`"));
}

#[test]
fn an_account_type_gives_the_owner_and_the_discriminator() {
    let squads = super::idl::Idl::parse(&read("definitions/solana.org/programs/squads/idl.json")).unwrap();
    let layouts = [ProgramLayouts { program: &squads.program, accounts: &squads.accounts }];
    let applies = json!({ "account": "{inputs.multisig}", "accountType": "Multisig", "message": "not a multisig" });
    let kind = json!({ "name": "multisig", "owner": SQUADS, "accountType": "Multisig",
                       "authorities": [{ "field": "Multisig.config_authority" }] });

    assert_eq!(
        resolve_fields(&applies, &layouts).unwrap(),
        json!({ "account": "{inputs.multisig}", "owner": SQUADS, "discriminator": "e07479ba44a14fec",
                "message": "not a multisig" })
    );
    assert_eq!(
        resolve_fields(&kind, &layouts).unwrap(),
        json!({ "name": "multisig", "owner": SQUADS, "discriminator": "e07479ba44a14fec",
                "authorities": [{ "offset": "40" }] })
    );
}

#[test]
fn the_owner_of_a_field_read_picks_its_idl() {
    let pump = super::idl::Idl::parse(&read("definitions/chewing.glass/programs/pumpFun/upstream.json")).unwrap();
    let squads = super::idl::Idl::parse(&read("definitions/solana.org/programs/squads/idl.json")).unwrap();
    let layouts = [
        ProgramLayouts { program: &pump.program, accounts: &pump.accounts },
        ProgramLayouts { program: &squads.program, accounts: &squads.accounts },
    ];
    let read =
        json!({ "u64": { "account": "{inputs.multisig}", "owner": SQUADS, "field": "Multisig.transaction_index" } });

    assert_eq!(resolve_fields(&read, &layouts).unwrap()["u64"]["owner"], SQUADS);
    assert!(resolve_fields(
        &json!({ "u64": { "account": "{inputs.multisig}", "field": "Multisig.transaction_index" } }),
        &layouts
    )
    .is_err());
}

#[test]
fn a_field_after_a_type_alias_has_its_offset() {
    let klend = super::idl::Idl::parse(&read("definitions/chewing.glass/programs/kamino/upstream.json")).unwrap();
    let layouts = [ProgramLayouts { program: &klend.program, accounts: &klend.accounts }];
    let read = json!({ "u64": { "account": "{accounts.reserve}", "field": "Reserve.collateral.mint_total_supply" } });

    assert_eq!(resolve_fields(&read, &layouts).unwrap()["u64"]["offset"], "2592");
}
