//! The names of IDL accounts that a document can hold in place of bytes: a PDA of an instruction
//! account, an account type, an authority field, and a field read of another IDL of the file.

use serde_json::{json, Value};

use super::layout::{resolve_fields, ProgramLayouts};
use super::tests::read;
use super::{resolve_program, IdlTexts, ProgramText};
use crate::Catalog;

const PUMP: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";
const SQUADS: &str = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";

/// The recipe accounts of an explicit entry, resolved with the IDLs `pumpFun` and `squads`.
fn resolved_accounts(accounts: Value) -> Result<Value, String> {
    let program = json!({
        "organization": "solana.org",
        "programName": "test",
        "cluster": "mainnet",
        "implementations": { "test": { "recipe": { "kind": "static", "accounts": accounts, "instructions": [] } } },
    });
    let text = program.to_string();
    let idls = IdlTexts::from([
        ("pumpFun".to_owned(), read("definitions/chewing.glass/idls/fetched/pumpFun/upstream.json")),
        ("squads".to_owned(), read("definitions/solana.org/idls/fetched/squads/idl.json")),
    ]);
    let documents = resolve_program(ProgramText { text: &text, path: None }, &idls, &Catalog::default());

    documents
        .map(|mut documents| documents.remove(0).value["recipe"]["accounts"].clone())
        .map_err(|report| report.diagnostics.iter().map(|diagnostic| diagnostic.message.clone()).collect())
}

#[test]
fn a_pda_reference_takes_the_program_and_the_constant_seeds_from_the_idl() {
    let reference =
        json!({ "instruction": "pumpFun.buy", "account": "bonding_curve", "seeds": { "mint": "{inputs.mint}" } });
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
            "address": { "pda": { "name": "programMetadata.canonical", "seeds": {
                "program": "{inputs.program}",
                "seed": { "value": "69646c00000000000000000000000000", "encoding": "hex" }
            } } }
        }] } } },
    });
    let text = program.to_string();
    let idls = IdlTexts::from([(
        "programMetadata".to_owned(),
        read("definitions/solana.org/idls/fetched/programMetadata/tree.json"),
    )]);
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
        "instruction": "pumpFun.buy", "account": "bonding_curve", "seeds": seeds
    } } }])
    };

    assert!(resolved_accounts(address(json!({}))).unwrap_err().contains("needs the seed `mint`"));
    assert!(resolved_accounts(address(json!({ "mint": "{inputs.mint}", "user": "{inputs.user}" })))
        .unwrap_err()
        .contains("has no seed `user`"));
}

#[test]
fn an_account_type_gives_the_owner_and_the_discriminator() {
    let squads = super::idl::Idl::parse(&read("definitions/solana.org/idls/fetched/squads/idl.json")).unwrap();
    let layouts = [ProgramLayouts { name: "squads", program: &squads.program, accounts: &squads.accounts }];
    let applies =
        json!({ "account": "{inputs.multisig}", "accountType": "squads.Multisig", "message": "not a multisig" });
    let kind = json!({ "name": "multisig", "owner": SQUADS, "accountType": "squads.Multisig",
                       "authorities": [{ "field": "squads.Multisig.config_authority" }] });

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
fn the_prefix_of_a_field_read_picks_its_idl() {
    let pump = super::idl::Idl::parse(&read("definitions/chewing.glass/idls/fetched/pumpFun/upstream.json")).unwrap();
    let squads = super::idl::Idl::parse(&read("definitions/solana.org/idls/fetched/squads/idl.json")).unwrap();
    let layouts = [
        ProgramLayouts { name: "pumpFun", program: &pump.program, accounts: &pump.accounts },
        ProgramLayouts { name: "squads", program: &squads.program, accounts: &squads.accounts },
    ];
    let field = |field: &str, owner: Option<&str>| {
        let mut read = json!({ "account": "{inputs.multisig}", "field": field });
        if let Some(owner) = owner {
            read["owner"] = json!(owner);
        }

        resolve_fields(&json!({ "u64": read }), &layouts)
    };

    assert_eq!(field("squads.Multisig.transaction_index", None).unwrap()["u64"]["owner"], SQUADS);
    assert_eq!(field("squads.Multisig.transaction_index", Some(SQUADS)).unwrap()["u64"]["owner"], SQUADS);
    assert!(field("squads.Multisig.transaction_index", Some(PUMP)).unwrap_err().contains("is not the program"));
    assert!(field("Multisig.transaction_index", None).unwrap_err().contains("names no IDL"));
    assert!(field("pumpFun.Multisig.transaction_index", None).unwrap_err().contains("has no account"));
    assert!(field("squad.Multisig.transaction_index", None).unwrap_err().contains("did you mean `squads`?"));
}

#[test]
fn a_field_after_a_type_alias_has_its_offset() {
    let klend = super::idl::Idl::parse(&read("definitions/chewing.glass/idls/fetched/klend/upstream.json")).unwrap();
    let layouts = [ProgramLayouts { name: "klend", program: &klend.program, accounts: &klend.accounts }];
    let read =
        json!({ "u64": { "account": "{accounts.reserve}", "field": "klend.Reserve.collateral.mint_total_supply" } });

    assert_eq!(resolve_fields(&read, &layouts).unwrap()["u64"]["offset"], "2592");
}
