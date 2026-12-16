//! The message of a Token-2022 transfer: the labels of the signer's book, an optional memo, and the
//! implementation that a mint's transfer fee picks.

use intents_engine::{EngineError, Payers, Recipe, Resolution};
use intents_render::{Column, Name, NameSource, Values};
use intents_spec::chain::token::{ACCOUNT_TYPE_MINT, TOKEN_2022_PROGRAM, TOKEN_ACCOUNT_LEN};
use intents_spec::registry::labels::{KindV1, LabelV1, LabelsHeaderV1, LABELS_DISCRIMINATOR};
use intents_spec::wire::PodU32;
use intents_spec::Address;

use crate::test_support::{account, chain, Compiled};
use crate::{Account, AccountMap, PlanError};

const FROM: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const TO: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
const MINT: &str = "2b1kV6DkPAnxd5ixfnxCpjxmKwqjjaYmCZfHsFu24GXo";
const TRANSFER_FEE_CONFIG: u16 = 1;
const METADATA_POINTER: u16 = 18;

const TRANSFER: &str = include_str!("../../../../definitions/chewing.glass/implementations/token2022/transfer.json");
const WITH_FEE: &str =
    include_str!("../../../../definitions/chewing.glass/implementations/token2022/transfer/withTransferFee.json");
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

/// The message of `implementation` for the fixture's intent with `memo`, or the error of its
/// `applies` checks.
fn message(implementation: &str, memo: &str, chain: &AccountMap, names: &[Name]) -> Result<String, EngineError> {
    let id = serde_json::from_str::<serde_json::Value>(implementation).unwrap()["id"].as_str().unwrap().to_owned();
    let intent = INTENT
        .replace(r#""memo": null"#, &format!(r#""memo": {memo}"#))
        .replace("chewing.glass/token2022.transfer@^1", &format!("{id}@^1"));
    let compiled = Compiled::compile(implementation, &intent);
    let nobody = Address::default();
    let payers = Payers { fee: &nobody, rent: &nobody };
    let mut recipe = Recipe::parse(&compiled.interface, &compiled.implementation, &compiled.intent, payers)?;

    assert!(matches!(recipe.resolve(chain)?, Resolution::Complete));
    let values = Values { names, ..Values::new(&recipe, chain) };

    Ok(values.render(recipe.implementation().message()?, Column::Message).unwrap())
}

fn book_name(address: &str, label: &str) -> Name {
    Name {
        address: account(address),
        label: label.to_owned(),
        source: NameSource::SignersBook { owner: account(FROM) },
    }
}

fn book(entries: &[(&str, &str)]) -> Account {
    let kind = KindV1::new("wallet").unwrap();
    let entries: Vec<LabelV1> = entries
        .iter()
        .map(|(address, label)| {
            LabelV1::new(&account(FROM), account(address), intents_spec::wire::Index::new(0), label).unwrap()
        })
        .collect();
    let header = LabelsHeaderV1 {
        authority: account(FROM),
        owner: account(FROM),
        kind_count: 1,
        count: PodU32::new(u32::try_from(entries.len()).unwrap()),
        ..LabelsHeaderV1::default()
    };
    let data = [
        &LABELS_DISCRIMINATOR[..],
        bytemuck::bytes_of(&header),
        bytemuck::bytes_of(&kind),
        bytemuck::cast_slice(&entries),
    ]
    .concat();

    Account { owner: intents_registry_client::REGISTRY_PROGRAM, lamports: 1, data }
}

#[test]
fn a_label_of_the_signers_book_prints_in_place_of_its_address() {
    let mut chain = chain_with_mint(mint(&[]));
    let book_address = intents_registry_client::labels_address(&account(FROM), "").unwrap();
    let entries = [(MINT, "BNKR"), (FROM, "my vault"), (TO, "solflare-main")];
    chain.insert_fetched(&[book_address], vec![Some(book(&entries))]);
    let names = crate::labels::book_names(&chain, Some(&book_address), &[account(FROM)]).unwrap();

    assert_eq!(
        message(TRANSFER, "null", &chain, &names).unwrap(),
        r#"transfer 100 BNKR from "my vault" to solflare-main"#
    );
}

#[test]
fn a_book_that_holds_a_label_twice_in_any_case_is_refused() {
    let mut chain = chain_with_mint(mint(&[]));
    let book_address = intents_registry_client::labels_address(&account(FROM), "").unwrap();
    chain.insert_fetched(&[book_address], vec![Some(book(&[(MINT, "BNKR"), (TO, "bnkr")]))]);

    let refused = crate::labels::book_names(&chain, Some(&book_address), &[account(FROM)]);

    assert_eq!(refused, Err(PlanError::BookRepeatsALabel(book_address)));
}

#[test]
fn any_other_label_prints_beside_its_address() {
    let chain = chain_with_mint(mint(&[]));
    let derived =
        Name { address: account(TO), label: "multisig vault 0".to_owned(), source: NameSource::Implementation };
    let reserved = book_name(MINT, "SOL");

    assert_eq!(
        message(TRANSFER, "null", &chain, &[derived, reserved]).unwrap(),
        format!("transfer 100 {MINT} from {FROM} to {TO} (\"multisig vault 0\")")
    );
}

#[test]
fn an_absent_memo_leaves_its_clause_out() {
    let chain = chain_with_mint(mint(&[]));
    let names = [book_name(TO, "solflare-main")];

    assert_eq!(
        message(TRANSFER, r#""rent""#, &chain, &names).unwrap(),
        format!("transfer 100 {MINT} from {FROM} to solflare-main; memo rent")
    );
    assert_eq!(
        message(TRANSFER, r#""""#, &chain, &names).unwrap(),
        format!("transfer 100 {MINT} from {FROM} to solflare-main; memo \"\"")
    );
    assert_eq!(
        message(TRANSFER, "null", &chain, &names).unwrap(),
        format!("transfer 100 {MINT} from {FROM} to solflare-main")
    );
}

/// Only the implementation for a mint with a transfer fee config prints the fee, and the other
/// refuses such a mint.
#[test]
fn a_mint_with_a_transfer_fee_config_takes_the_implementation_that_prints_the_fee() {
    let plain = chain_with_mint(mint(&[METADATA_POINTER]));
    let fee = chain_with_mint(mint(&[METADATA_POINTER, TRANSFER_FEE_CONFIG]));
    let names = [book_name(MINT, "BNKR")];

    assert_eq!(message(TRANSFER, "null", &plain, &names).unwrap(), format!("transfer 100 BNKR from {FROM} to {TO}"));
    assert_eq!(
        message(TRANSFER, "null", &chain_with_mint(mint(&[])), &names).unwrap(),
        format!("transfer 100 BNKR from {FROM} to {TO}")
    );
    assert_eq!(
        message(TRANSFER, "null", &fee, &names),
        Err(EngineError::AppliesFailed { applies: intents_spec::Index::new(0) })
    );

    assert_eq!(
        message(WITH_FEE, "null", &fee, &names).unwrap(),
        format!("transfer 100 BNKR from {FROM} to {TO}, less transfer fee that mint withholds")
    );
    assert_eq!(
        message(WITH_FEE, "null", &plain, &names),
        Err(EngineError::AppliesFailed { applies: intents_spec::Index::new(0) })
    );
}
