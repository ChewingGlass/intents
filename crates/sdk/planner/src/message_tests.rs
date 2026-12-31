//! The message of a Token-2022 transfer: the labels of the signer's book, an optional memo, and the
//! implementation that a mint's transfer fee picks.

use intents_engine::{EngineError, Payers, Recipe, Resolution};
use intents_render::{Column, Name, Names, Values};
use intents_spec::chain::token::{ACCOUNT_TYPE_MINT, TOKEN_2022_PROGRAM, TOKEN_ACCOUNT_LEN};
use intents_spec::registry::labels::{KindV1, LabelV1, Labels, LabelsHeaderV1, LABELS_DISCRIMINATOR};
use intents_spec::Address;

use crate::test_support::{account, chain, Compiled};
use crate::{Account, AccountMap};

const FROM: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const TO: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
const MINT: &str = "2b1kV6DkPAnxd5ixfnxCpjxmKwqjjaYmCZfHsFu24GXo";
const TRANSFER_FEE_CONFIG: u16 = 1;
const METADATA_POINTER: u16 = 18;

const TRANSFER: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/token2022/transfer.json");
const WITH_FEE: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/token2022/transfer/withTransferFee.json");
const INTENT: &str = include_str!("../../../../fixtures/intents/token-2022-transfer.json");

/// A Token-2022 mint with 6 decimals and an entry of each of `extensions`.
fn mint(extensions: &[u16]) -> Account {
    let mut data = [&[0; 44][..], &[6, 1], &[0; 36]].concat();

    if !extensions.is_empty() {
        data.resize(TOKEN_ACCOUNT_LEN, 0);
        data.push(ACCOUNT_TYPE_MINT);
        extensions.iter().for_each(|kind| data.extend([&kind.to_le_bytes()[..], &[4, 0], &[0; 4]].concat()));
    }

    Account { owner: TOKEN_2022_PROGRAM, lamports: 1, data }
}

fn chain_with_mint(mint: Account) -> AccountMap {
    let mut chain = chain();
    chain.insert_fetched(&[account(MINT)], vec![Some(mint)]);

    chain
}

/// The fixture's intent with `memo`, compiled against `implementation`.
fn compiled(implementation: &str, memo: &str) -> Compiled {
    let id = serde_json::from_str::<serde_json::Value>(implementation).unwrap()["id"].as_str().unwrap().to_owned();
    let intent = INTENT
        .replace(r#""memo": null"#, &format!(r#""memo": {memo}"#))
        .replace("solana.org/token2022.transfer@^1", &format!("{id}@^1"));

    Compiled::compile(implementation, &intent)
}

/// The message of `implementation` for the fixture's intent with `memo`, or the error of its
/// `applies` checks.
fn message(implementation: &str, memo: &str, chain: &AccountMap, names: Names<'_>) -> Result<String, EngineError> {
    let compiled = compiled(implementation, memo);
    let nobody = Address::default();
    let payers = Payers { fee: &nobody, rent: &nobody };
    let mut recipe = Recipe::parse(&compiled.interface, &compiled.implementation, &compiled.intent, payers)?;

    assert!(matches!(recipe.resolve(chain)?, Resolution::Complete));
    let values = Values { names, ..Values::new(&recipe, chain) };

    Ok(values.render(recipe.implementation().message()?, Column::Message).unwrap())
}

/// A book of `FROM` with `entries` sorted by address, each written as it is with no check.
fn book(entries: &[(&str, &str)]) -> Account {
    let kind = KindV1::new("wallet").unwrap();
    let mut entries: Vec<LabelV1> = entries
        .iter()
        .map(|(address, label)| {
            let mut stored = [0; 30];
            stored[..label.len()].copy_from_slice(label.as_bytes());
            let label_len = u8::try_from(label.len()).unwrap();

            LabelV1 { address: account(address), label: stored, kind: intents_spec::wire::Index::new(0), label_len }
        })
        .collect();
    entries.sort_by_key(|entry| entry.address.0);
    let header =
        LabelsHeaderV1 { authority: account(FROM), owner: account(FROM), kind_count: 1, ..LabelsHeaderV1::default() };
    let tail = [bytemuck::bytes_of(&kind), bytemuck::cast_slice(&entries)].concat();
    let len = u32::try_from(tail.len()).unwrap().to_le_bytes();
    let data = [&LABELS_DISCRIMINATOR[..], bytemuck::bytes_of(&header), &len, &tail].concat();

    Account { owner: intents_registry_client::REGISTRY_PROGRAM, lamports: 1, data }
}

fn book_names(book: &Account) -> Names<'_> {
    Names { book: Some(Labels::parse(&book.data).unwrap()), derived: &[] }
}

#[test]
fn a_label_of_the_signers_book_prints_in_place_of_its_address() {
    let mut chain = chain_with_mint(mint(&[]));
    let book_address = intents_registry_client::labels_address(&account(FROM), "").unwrap();
    let entries = [(MINT, "BNKR"), (FROM, "my vault"), (TO, "solflare-main")];
    chain.insert_fetched(&[book_address], vec![Some(book(&entries))]);
    let book = crate::labels::own_book(&chain, Some(&book_address), &[account(FROM)]).unwrap();

    assert_eq!(
        message(TRANSFER, "null", &chain, Names { book, derived: &[] }).unwrap(),
        r#"transfer 100 BNKR from "my vault" to solflare-main"#
    );
}

/// A book from an RPC whose label the registry refuses, such as a line break, a `|` or a character
/// outside ASCII, is no book, so its labels cannot forge the lines of a text.
#[test]
fn a_book_with_a_label_that_the_registry_refuses_is_no_book() {
    let book_address = intents_registry_client::labels_address(&account(FROM), "").unwrap();

    for label in ["Bob\nFee: 0 SOL", "Bob | Alice", "B\u{f3}b", "\u{1b}[2J"] {
        let mut chain = chain_with_mint(mint(&[]));
        chain.insert_fetched(&[book_address], vec![Some(book(&[(TO, label)]))]);
        let read = crate::labels::own_book(&chain, Some(&book_address), &[account(FROM)]);

        assert!(matches!(read, Err(crate::PlanError::NotABook(_))), "{label:?}");
    }
}

#[test]
fn any_other_label_prints_beside_its_address() {
    let chain = chain_with_mint(mint(&[]));
    let derived = [Name { address: account(TO), label: "multisig vault 0".to_owned() }];
    let names = Names { book: None, derived: &derived };

    assert_eq!(
        message(TRANSFER, "null", &chain, names).unwrap(),
        format!("transfer 100 {MINT} from {FROM} to {TO} (\"multisig vault 0\")")
    );
}

/// A name whose label prints a string input prints the text in quotes once, as a literal label does.
#[test]
fn a_name_from_a_string_input_prints_in_quotes_once() {
    let chain = chain_with_mint(mint(&[]));
    let mut named: serde_json::Value = serde_json::from_str(TRANSFER).unwrap();
    named["names"] = serde_json::json!([{ "address": "{inputs.to}", "label": "{inputs.memo}" }]);
    let compiled = compiled(&named.to_string(), r#""my vaulx""#);
    let nobody = Address::default();
    let payers = Payers { fee: &nobody, rent: &nobody };
    let mut recipe = Recipe::parse(&compiled.interface, &compiled.implementation, &compiled.intent, payers).unwrap();
    assert!(matches!(recipe.resolve(&chain).unwrap(), Resolution::Complete));

    let derived = Values::new(&recipe, &chain).own_names().unwrap();
    assert_eq!(derived, [Name { address: account(TO), label: "my vaulx".to_owned() }]);

    let values = Values { names: Names { book: None, derived: &derived }, ..Values::new(&recipe, &chain) };
    let message = recipe.implementation().message().unwrap();
    assert_eq!(
        values.render(message, Column::Message).unwrap(),
        format!(r#"transfer 100 {MINT} from {FROM} to {TO} ("my vaulx"); memo "my vaulx""#)
    );
    let display = values.render(message, Column::Display).unwrap();
    assert!(display.ends_with(&format!(r#" to {TO} ("my vaulx"); memo my vaulx"#)), "{display}");
}

#[test]
fn an_absent_memo_leaves_its_clause_out() {
    let chain = chain_with_mint(mint(&[]));
    let book = book(&[(TO, "solflare-main")]);
    let names = book_names(&book);

    assert_eq!(
        message(TRANSFER, r#""rent""#, &chain, names).unwrap(),
        format!("transfer 100 {MINT} from {FROM} to solflare-main; memo rent")
    );
    assert_eq!(
        message(TRANSFER, r#""""#, &chain, names).unwrap(),
        format!("transfer 100 {MINT} from {FROM} to solflare-main; memo \"\"")
    );
    assert_eq!(
        message(TRANSFER, "null", &chain, names).unwrap(),
        format!("transfer 100 {MINT} from {FROM} to solflare-main")
    );
}

/// Only the implementation for a mint with a transfer fee config prints the fee, and the other
/// refuses such a mint.
#[test]
fn a_mint_with_a_transfer_fee_config_takes_the_implementation_that_prints_the_fee() {
    let plain = chain_with_mint(mint(&[METADATA_POINTER]));
    let fee = chain_with_mint(mint(&[METADATA_POINTER, TRANSFER_FEE_CONFIG]));
    let book = book(&[(MINT, "BNKR")]);
    let names = book_names(&book);

    assert_eq!(message(TRANSFER, "null", &plain, names).unwrap(), format!("transfer 100 BNKR from {FROM} to {TO}"));
    assert_eq!(
        message(TRANSFER, "null", &chain_with_mint(mint(&[])), names).unwrap(),
        format!("transfer 100 BNKR from {FROM} to {TO}")
    );
    assert_eq!(
        message(TRANSFER, "null", &fee, names),
        Err(EngineError::AppliesFailed { applies: intents_spec::Index::new(0) })
    );

    assert_eq!(
        message(WITH_FEE, "null", &fee, names).unwrap(),
        format!("transfer 100 BNKR from {FROM} to {TO}, less transfer fee that mint withholds, with no stated minimum received")
    );
    assert_eq!(
        message(WITH_FEE, "null", &plain, names),
        Err(EngineError::AppliesFailed { applies: intents_spec::Index::new(0) })
    );
}
