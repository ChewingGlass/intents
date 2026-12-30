//! The message of a Token-2022 transfer: the labels of the signer's book, an optional memo, and the
//! implementation that a mint's transfer fee picks.

use intents_engine::{EngineError, Payers, Recipe, Resolution};
use intents_render::{Column, Name, Names, OwnAccounts, RenderError, Values};
use intents_spec::chain::token::{ACCOUNT_TYPE_MINT, TOKEN_2022_PROGRAM, TOKEN_ACCOUNT_LEN};
use intents_spec::registry::labels::{KindV1, LabelV1, Labels, LabelsHeaderV1, LABELS_DISCRIMINATOR};
use intents_spec::registry::scope::{ScopeHeader, ScopeKind};
use intents_spec::wire::Checked;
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

/// The message of `implementation` for the fixture's intent with `memo`, or the error of its
/// `applies` checks.
fn message(implementation: &str, memo: &str, chain: &AccountMap, names: Names<'_>) -> Result<String, EngineError> {
    rendered(implementation, memo, chain, names).map(|rendered| rendered.unwrap())
}

/// [`message`], with the render's own error.
fn rendered(
    implementation: &str,
    memo: &str,
    chain: &AccountMap,
    names: Names<'_>,
) -> Result<Result<String, RenderError>, EngineError> {
    let id = serde_json::from_str::<serde_json::Value>(implementation).unwrap()["id"].as_str().unwrap().to_owned();
    let intent = INTENT
        .replace(r#""memo": null"#, &format!(r#""memo": {memo}"#))
        .replace("solana.org/token2022.transfer@^1", &format!("{id}@^1"));
    let compiled = Compiled::compile(implementation, &intent);
    let nobody = Address::default();
    let payers = Payers { fee: &nobody, rent: &nobody };
    let mut recipe = Recipe::parse(&compiled.interface, &compiled.implementation, &compiled.intent, payers)?;

    assert!(matches!(recipe.resolve(chain)?, Resolution::Complete));
    let values = Values { names, ..Values::new(&recipe, chain) };

    Ok(values.render(recipe.implementation().message()?, Column::Message))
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
    Names { book: Some(Labels::parse(&book.data).unwrap()), own: None, derived: &[] }
}

#[test]
fn a_label_of_the_signers_book_prints_in_place_of_its_address() {
    let mut chain = chain_with_mint(mint(&[]));
    let book_address = intents_registry_client::labels_address(&account(FROM), "").unwrap();
    let entries = [(MINT, "BNKR"), (FROM, "my vault"), (TO, "solflare-main")];
    chain.insert_fetched(&[book_address], vec![Some(book(&entries))]);
    let book = crate::labels::own_book(&chain, Some(&book_address), &[account(FROM)]).unwrap();

    assert_eq!(
        message(TRANSFER, "null", &chain, Names { book, own: None, derived: &[] }).unwrap(),
        r#"transfer 100 BNKR from "my vault" to solflare-main"#
    );
}

/// The own accounts of `FROM`, with `TO` standing for its own scope.
fn own_of_from_at_to() -> Option<OwnAccounts> {
    let header =
        ScopeHeader { creator: account(FROM), kind: Checked::new(ScopeKind::Own), ..bytemuck::Zeroable::zeroed() };

    OwnAccounts::of_own_scope(account(TO), &header)
}

/// The principal and its own scope print as their own labels, in place of their addresses, unless the
/// book labels them.
#[test]
fn the_principal_and_its_own_scope_print_as_own_labels() {
    let mut chain = chain_with_mint(mint(&[]));
    let own = own_of_from_at_to();

    assert_eq!(
        message(TRANSFER, "null", &chain, Names { book: None, own, derived: &[] }).unwrap(),
        format!(r#"transfer 100 {MINT} from "my vault" to "my scope""#)
    );

    let book_address = intents_registry_client::labels_address(&account(FROM), "").unwrap();
    chain.insert_fetched(&[book_address], vec![Some(book(&[(FROM, "Bunker 0"), (TO, "Main rules")]))]);
    let book = crate::labels::own_book(&chain, Some(&book_address), &[account(FROM)]).unwrap();

    assert_eq!(
        message(TRANSFER, "null", &chain, Names { book, own, derived: &[] }).unwrap(),
        format!(r#"transfer 100 {MINT} from "Bunker 0" to "Main rules""#)
    );
}

/// A text input that reads as an own label would print the same bytes as one, so the message refuses
/// it. A text that only holds one of the words prints.
#[test]
fn a_text_input_that_reads_as_an_own_label_is_refused() {
    let chain = chain_with_mint(mint(&[]));
    let render = |memo: &str| rendered(TRANSFER, &format!("{memo:?}"), &chain, Names::default()).unwrap();

    for memo in ["my vault", "My Scope", "Vault 3"] {
        assert_eq!(render(memo), Err(RenderError::OwnLabelText), "{memo}");
    }

    assert!(render("my vault rent").unwrap().ends_with("; memo \"my vault rent\""));
}

/// A name whose label prints a string input that reads as an own label is refused, as the message is.
#[test]
fn a_name_rendered_from_an_own_label_text_is_refused() {
    let chain = chain_with_mint(mint(&[]));
    let mut named: serde_json::Value = serde_json::from_str(TRANSFER).unwrap();
    named["names"] = serde_json::json!([{ "address": "{inputs.to}", "label": "{inputs.memo}" }]);
    let named = named.to_string();
    let names = |memo: &str| {
        let intent = INTENT.replace(r#""memo": null"#, &format!(r#""memo": "{memo}""#));
        let compiled = Compiled::compile(&named, &intent);
        let nobody = Address::default();
        let payers = Payers { fee: &nobody, rent: &nobody };
        let mut recipe =
            Recipe::parse(&compiled.interface, &compiled.implementation, &compiled.intent, payers).unwrap();
        assert!(matches!(recipe.resolve(&chain).unwrap(), Resolution::Complete));

        Values::new(&recipe, &chain)
            .own_names()
            .map(|names| names.into_iter().map(|name| name.label).collect::<Vec<_>>())
    };

    assert_eq!(names("Treasury"), Ok(vec!["Treasury".to_owned()]));
    assert_eq!(names("my vault"), Err(RenderError::OwnLabelText));
}

/// A scope of another kind names no own accounts, so it never prints as `my scope`.
#[test]
fn only_an_own_scope_names_own_accounts() {
    let header =
        ScopeHeader { creator: account(FROM), kind: Checked::new(ScopeKind::Indexed), ..bytemuck::Zeroable::zeroed() };

    assert_eq!(OwnAccounts::of_own_scope(account(TO), &header), None);
    assert!(own_of_from_at_to().is_some());
}

/// A scope that is not the principal's own prints its address.
#[test]
fn another_scope_prints_its_address() {
    let chain = chain_with_mint(mint(&[]));
    let own = OwnAccounts::of(account(FROM));

    assert_eq!(
        message(TRANSFER, "null", &chain, Names { book: None, own, derived: &[] }).unwrap(),
        format!(r#"transfer 100 {MINT} from "my vault" to {TO}"#)
    );
}

#[test]
fn any_other_label_prints_beside_its_address() {
    let chain = chain_with_mint(mint(&[]));
    let derived = [Name { address: account(TO), label: "multisig vault 0".to_owned() }];
    let reserved = book(&[(MINT, "SOL")]);
    let names = Names { derived: &derived, ..book_names(&reserved) };

    assert_eq!(
        message(TRANSFER, "null", &chain, names).unwrap(),
        format!("transfer 100 {MINT} from {FROM} to {TO} (\"multisig vault 0\")")
    );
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
