//! A scope limit `<input> in label book`: the input's address must be in the own label book of the
//! step's principal. The step names the book in its label hints.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the fixtures panic like the tests that call them"
)]

use anchor_lang::Address;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::PlanRequest;
use intents_program_testing::{definitions, prepare_request};
use intents_registry_client as registry_client;
use intents_spec::registry::checks::BundleForm;
use intents_spec::registry::scope::{Scope, ScopeOp};
use intents_spec::BaseType;
use registry::intent_args::AccountSlot;
use registry::{NarrowScopeArgs, RegistryError, ScopeEntryArgs, ScopeLimitArgs, ScopeUpdate};

use crate::check_render::Rendered;
use crate::client::system_program;
use crate::execute::{change_own_scope, BundleTerms, Transfer};
use crate::intents::spec_address;
use crate::labels::{entry, solana};
use crate::svm::{funded, send, send_plan, Failure, SOL};
use crate::vector::own_scope;

/// The transfer interface, with `to` in the principal's book.
fn known_recipient(input: &str, value: [u8; 32], base: BaseType) -> ScopeEntryArgs {
    let limit = ScopeLimitArgs {
        input: solana_sha256_hasher::hash(input.as_bytes()).to_bytes(),
        value,
        operator: ScopeOp::InLabelBook.into(),
        value_type: [base.into(), 0],
    };

    ScopeEntryArgs {
        rule: "interface:solana.org/token.transfer@^1".into(),
        limits: vec![limit],
        interface: Some(AccountSlot::new(0)),
        implementation: None,
        effect: 0,
    }
}

/// Replaces the entries of the own scope of `from` with the one known recipient entry.
fn limit_to_known_recipients(setup: &mut Transfer) {
    let scope = setup.svm.get_account(&own_scope::address(&setup.from.pubkey())).unwrap();
    let hashes =
        Scope::parse(&scope.data).unwrap().entries.iter().map(|entry| sha256(bytemuck::bytes_of(entry))).collect();
    let narrow = ScopeUpdate::Narrow(NarrowScopeArgs { remove: hashes, replace: Vec::new() });
    change_own_scope(&mut setup.svm, &setup.from, narrow, &[]).unwrap();

    let widen = ScopeUpdate::Widen(vec![known_recipient("to", [0; 32], BaseType::Address)]);
    let interface = setup.published.accounts.interface_version;
    change_own_scope(&mut setup.svm, &setup.from, widen, &[interface]).unwrap();
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    solana_sha256_hasher::hash(bytes).to_bytes()
}

pub(crate) fn book_of(owner: &Address) -> Address {
    Address::new_from_array(registry_client::labels_address(&spec_address(owner), "").unwrap().0)
}

/// `owner` labels `address` in its own book.
pub(crate) fn label(setup: &mut Transfer, owner: &Keypair, address: &Address, text: &str) {
    let owner_address = spec_address(&owner.pubkey());
    let entries = [entry(address, text, "wallet")];
    let add = registry_client::add_labels(&owner_address, &owner_address, &owner_address, "", &entries).unwrap();

    send(&mut setup.svm, &[solana(add)], &[owner]).unwrap();
}

pub(crate) fn transfer(setup: &mut Transfer, book: Option<Address>) -> Result<(), Failure> {
    let step = setup.step("system.token.transfer", &system_program(), SOL)?;
    let terms = BundleTerms { principal: Some(setup.from.pubkey()), book, ..BundleTerms::default() };
    let bundle = setup.bundle_with(&[step], &terms)?;

    setup.send(&bundle)
}

fn limited_transfer() -> Transfer {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    limit_to_known_recipients(&mut setup);

    setup
}

#[test]
fn an_in_label_book_limit_admits_only_an_address_in_the_principals_book() {
    let mut setup = limited_transfer();
    let book = book_of(&setup.from.pubkey());
    let missing = transfer(&mut setup, Some(book)).unwrap_err();
    assert!(missing.is(RegistryError::OutOfScope), "{missing}");

    let from = setup.from.insecure_clone();
    label(&mut setup, &from, &Keypair::new().pubkey(), "Alice");
    let unknown = transfer(&mut setup, Some(book)).unwrap_err();
    assert!(unknown.is(RegistryError::OutOfScope), "{unknown}");

    let to = setup.to.pubkey();
    label(&mut setup, &from, &to, "Bob");
    transfer(&mut setup, Some(book)).unwrap();

    let unhinted = transfer(&mut setup, None).unwrap_err();
    assert!(unhinted.is(RegistryError::OutOfScope), "{unhinted}");

    let stranger = funded(&mut setup.svm, SOL).unwrap();
    label(&mut setup, &stranger, &to, "Bob");
    let other_book = transfer(&mut setup, Some(book_of(&stranger.pubkey()))).unwrap_err();
    assert!(other_book.is(RegistryError::OutOfScope), "{other_book}");
}

/// The planner passes the principal's own book in `execute` when the scope limits an input to it.
#[test]
fn the_planner_passes_the_book_that_the_limit_reads() {
    let mut setup = limited_transfer();
    let from = setup.from.insecure_clone();
    let to = setup.to.pubkey();
    label(&mut setup, &from, &to, "Bob");
    let text = setup.intent("system.token.transfer", &system_program(), SOL);
    let documents = setup.published.compile(&text, &setup.fee_payer.pubkey()).unwrap();
    let request = PlanRequest { principal: Some(spec_address(&from.pubkey())), ..documents.request() };

    let plan = prepare_request(&setup.svm, &request, Vec::new()).unwrap();

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &from]).unwrap();
}

/// The limit names an address input that is not an array, and its value is zero.
#[test]
fn an_in_label_book_limit_takes_an_address_and_no_value() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    let interface = setup.published.accounts.interface_version;

    for limited in
        [known_recipient("amount", [0; 32], BaseType::U64), known_recipient("to", [1; 32], BaseType::Address)]
    {
        let widen = ScopeUpdate::Widen(vec![limited]);
        let refused = change_own_scope(&mut setup.svm, &setup.from, widen, &[interface]).unwrap_err();
        assert!(refused.is(RegistryError::InvalidScopeLimit), "{refused}");
    }
}

/// The text check reads the book before any step of the bundle runs.
#[test]
fn check_render_admits_only_an_address_in_the_principals_book() {
    let mut rendered = Rendered::new();
    let book = book_of(&rendered.setup.from.pubkey());
    let terms = BundleTerms { book: Some(book), ..rendered.terms() };
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let text = rendered.text(&[rendered.part(SOL)], &terms);
    limit_to_known_recipients(&mut rendered.setup);

    let unknown = rendered.check(&bundle, BundleForm::Steps, &text).unwrap_err();
    assert!(unknown.is(RegistryError::OutOfScope), "{unknown}");

    let from = rendered.setup.from.insecure_clone();
    let to = rendered.setup.to.pubkey();
    label(&mut rendered.setup, &from, &to, "Bob");
    rendered.check(&bundle, BundleForm::Steps, &text).unwrap();
}

/// The cost of an `in label book` limit against an entry with no limit, with the same keys.
#[test]
fn measure_an_in_label_book_limit() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    crate::execute::enforce(&mut setup.svm, &setup.from).unwrap();
    let book = book_of(&setup.from.pubkey());
    let from = setup.from.insecure_clone();
    let to = setup.to.pubkey();
    label(&mut setup, &from, &to, "Bob");
    let without = units(&mut setup, book);

    limit_to_known_recipients(&mut setup);
    let with = units(&mut setup, book);

    println!("MEASURE in label book limit: {} CU more, {without} CU without it", with - without);
}

pub(crate) fn units(setup: &mut Transfer, book: Address) -> u64 {
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let terms = BundleTerms { principal: Some(setup.from.pubkey()), book: Some(book), ..BundleTerms::default() };
    let bundle = setup.bundle_with(&[step], &terms).unwrap();
    let sent = crate::svm::send_plan(&mut setup.svm, &bundle, &[&setup.fee_payer, &setup.from]).unwrap();

    crate::svm::units_consumed(&sent.logs, &registry::ID).unwrap()
}
