//! A scope limit `<input> in label book`: the input's address must be in the own label book of the
//! step's principal. The step names the book in its arguments.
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
use intents_spec::registry::labels::{
    KindV1, LabelV1, LabelsHeaderV1, LABELS_DISCRIMINATOR, MAX_LABELS, NOT_RECIPIENT_KINDS, OWN_BOOK_NAME_HASH,
};
use intents_spec::registry::scope::{Scope, ScopeOp};
use intents_spec::BaseType;
use registry::intent_args::AccountSlot;
use registry::{EntryName, NarrowScopeArgs, RegistryError, ScopeEntryArgs, ScopeLimitArgs, ScopeUpdate};

use crate::check_render::{render_units, RenderCall, Rendered};
use crate::client::system_program;
use crate::execute::{change_own_scope, BundleTerms, TestStep, Transfer};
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
    let names = Scope::parse(&scope.data).unwrap().entries.iter().map(EntryName::of).collect();
    let narrow = ScopeUpdate::Narrow(NarrowScopeArgs { remove: names, replace: Vec::new() });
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
    label_of_kind(setup, owner, address, text, "wallet");
}

fn label_of_kind(setup: &mut Transfer, owner: &Keypair, address: &Address, text: &str, kind: &str) {
    let owner_address = spec_address(&owner.pubkey());
    let entries = [entry(address, text, kind)];
    let add = registry_client::add_labels(&owner_address, &owner_address, &owner_address, "", &entries).unwrap();

    send(&mut setup.svm, &[solana(add)], &[owner]).unwrap();
}

pub(crate) fn transfer(setup: &mut Transfer, book: Option<Address>) -> Result<(), Failure> {
    let to = setup.to.pubkey();
    transfer_to(setup, &to, book)
}

fn transfer_to(setup: &mut Transfer, to: &Address, book: Option<Address>) -> Result<(), Failure> {
    let step = setup.step_to("system.token.transfer", &system_program(), SOL, to)?;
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

/// Funds that a send moves to the own scope cannot come back. So the limit refuses the own scope,
/// also when the book labels it with a kind that can receive funds. The planner's simulation of the
/// `execute` refuses it with the same error.
#[test]
fn an_in_label_book_limit_refuses_the_principals_own_scope() {
    let mut setup = limited_transfer();
    let from = setup.from.insecure_clone();
    let book = book_of(&from.pubkey());
    let scope = own_scope::address(&from.pubkey());
    label_of_kind(&mut setup, &from, &scope, "Bunker 0 scope", "wallet");

    let refused = transfer_to(&mut setup, &scope, Some(book)).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");

    let text = setup.intent_to("system.token.transfer", &system_program(), SOL, &scope);
    let documents = setup.published.compile(&text, &setup.fee_payer.pubkey()).unwrap();
    let request = PlanRequest { principal: Some(spec_address(&from.pubkey())), ..documents.request() };
    let planned = prepare_request(&setup.svm, &request, Vec::new()).unwrap_err();
    let out_of_scope = format!(", {:?})", anchor_lang::Error::from(RegistryError::OutOfScope));
    assert!(format!("{planned:?}").contains(&out_of_scope), "{planned:?}");
}

/// A multisig and a scope are accounts of programs, so an entry of the kind `multisig` or `scope`
/// names no recipient. The same address of the kind `wallet` does.
#[test]
fn an_in_label_book_limit_refuses_an_entry_of_a_kind_that_cannot_receive_funds() {
    let mut setup = limited_transfer();
    let from = setup.from.insecure_clone();
    let book = book_of(&from.pubkey());
    let to = setup.to.pubkey();

    for kind in NOT_RECIPIENT_KINDS {
        label_of_kind(&mut setup, &from, &to, "Bob", kind);
        let refused = transfer(&mut setup, Some(book)).unwrap_err();
        assert!(refused.is(RegistryError::OutOfScope), "{kind}: {refused}");
    }

    label_of_kind(&mut setup, &from, &to, "Bob", "wallet");
    transfer(&mut setup, Some(book)).unwrap();
}

/// `check_render_v1` refuses a send to the own scope under the limit before it compares the text.
#[test]
fn check_render_refuses_the_principals_own_scope() {
    let mut rendered = Rendered::new();
    limit_to_known_recipients(&mut rendered.setup);
    let from = rendered.setup.from.insecure_clone();
    let book = book_of(&from.pubkey());
    let scope = own_scope::address(&from.pubkey());
    label_of_kind(&mut rendered.setup, &from, &scope, "Bunker 0 scope", "scope");

    let terms = BundleTerms { book: Some(book), ..rendered.terms() };
    let step = rendered.setup.step_to("system.token.transfer", &system_program(), SOL, &scope).unwrap();
    let step =
        TestStep { message_accounts: vec![spec_address(&rendered.setup.published.organization.address)], ..step };
    let bundle = rendered.setup.bundle_with(&[step], &terms).unwrap();

    let refused = rendered.check(&bundle, BundleForm::Steps, "").unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");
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
    let intent = rendered.setup.intent("system.token.transfer", &system_program(), SOL);
    let documents = rendered.setup.published.compile(&intent, &rendered.setup.fee_payer.pubkey()).unwrap();
    let request = PlanRequest { labels: Some(spec_address(&book)), ..documents.request() };
    let part = prepare_request(&rendered.setup.svm, &request, Vec::new()).unwrap().intents[0].part.clone();
    let labeled = rendered.text(&[part], &terms);
    assert!(labeled.contains(" to Bob"), "{labeled}");
    rendered.check(&bundle, BundleForm::Steps, &labeled).unwrap();
}

/// A book label prints as the book stores it, in the planner's text and in `check_render_v1`. Before,
/// a label such as `my vault` on another address printed on chain and as its address off chain.
#[test]
fn a_stored_label_prints_the_same_in_the_plan_and_on_chain() {
    let mut rendered = Rendered::new();
    let from = rendered.setup.from.insecure_clone();
    let to = rendered.setup.to.pubkey();
    let book = book_of(&from.pubkey());
    label(&mut rendered.setup, &from, &to, "my vault");

    let terms = BundleTerms { book: Some(book), ..rendered.terms() };
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let intent = rendered.setup.intent("system.token.transfer", &system_program(), SOL);
    let documents = rendered.setup.published.compile(&intent, &rendered.setup.fee_payer.pubkey()).unwrap();
    let request = PlanRequest { labels: Some(spec_address(&book)), ..documents.request() };
    let part = prepare_request(&rendered.setup.svm, &request, Vec::new()).unwrap().intents[0].part.clone();
    let text = rendered.text(&[part], &terms);

    assert!(text.contains(r#" to "my vault""#), "{text}");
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

/// Writes the own book of `owner` with `labeled` and enough other entries to hold `size`, sorted.
fn seed_book(svm: &mut anchor_v2_testing::litesvm::LiteSVM, owner: &Address, labeled: &[(Address, &str)], size: usize) {
    let entry = |address: &Address, label: &str| {
        LabelV1::new(spec_address(address), intents_spec::wire::Index::new(0), label).unwrap()
    };
    let others = (labeled.len()..size).map(|at| {
        let address = Address::new_from_array(sha256(&at.to_le_bytes()));
        entry(&address, &format!("n{at}"))
    });
    let mut entries: Vec<LabelV1> =
        labeled.iter().map(|(address, label)| entry(address, label)).chain(others).collect();
    entries.sort_by_key(|entry| entry.address.0);

    let header = LabelsHeaderV1 {
        authority: spec_address(owner),
        owner: spec_address(owner),
        name_hash: OWN_BOOK_NAME_HASH,
        kind_count: 1,
        ..LabelsHeaderV1::default()
    };
    let tail = [bytemuck::bytes_of(&KindV1::new("wallet").unwrap()), bytemuck::cast_slice(&entries)].concat();
    let len = u32::try_from(tail.len()).unwrap().to_le_bytes();
    let data = [&LABELS_DISCRIMINATOR[..], bytemuck::bytes_of(&header), &len, &tail].concat();
    let account = solana_account::Account {
        lamports: svm.minimum_balance_for_rent_exemption(data.len()),
        data,
        owner: registry::ID,
        executable: false,
        rent_epoch: 0,
    };

    svm.set_account(book_of(owner), account).unwrap();
}

/// The compute of an `in label book` limit and of a printed label at each size of the book, and of
/// an add and a remove at the front of a full book.
#[test]
fn measure_a_label_book_by_its_size() {
    for size in [1, 1_000, MAX_LABELS] {
        let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
        own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
        own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
        crate::execute::enforce(&mut setup.svm, &setup.from).unwrap();
        limit_to_known_recipients(&mut setup);
        seed_book(&mut setup.svm, &setup.from.pubkey(), &[(setup.to.pubkey(), "Bob")], size);
        let book = book_of(&setup.from.pubkey());
        let limit = units(&mut setup, book);

        let mut rendered = Rendered::new();
        let (from, to) = (rendered.setup.from.pubkey(), rendered.setup.to.pubkey());
        seed_book(&mut rendered.setup.svm, &from, &[(to, "Bob")], size);
        let terms = BundleTerms { book: Some(book_of(&from)), ..rendered.terms() };
        let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
        let calls = bundle.transaction.instructions.iter().take(1).collect();
        let call = RenderCall { principal: from, accounts: Vec::new(), calls, form: BundleForm::Steps };
        let render = render_units(&mut rendered.setup.svm, &rendered.setup.fee_payer, &call).unwrap();

        println!("MEASURE label book of {size}: in label book {limit} CU, check_render with a label {render} CU");
    }

    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let owner = setup.from.insecure_clone();
    let first = Address::new_from_array([0; 32]);
    seed_book(&mut setup.svm, &owner.pubkey(), &[], MAX_LABELS - 1);
    let owner_address = spec_address(&owner.pubkey());
    let entries = [entry(&first, "first", "wallet")];
    let add = registry_client::add_labels(&owner_address, &owner_address, &owner_address, "", &entries).unwrap();
    let added = send(&mut setup.svm, &[solana(add.clone())], &[&owner]).unwrap();
    let full = send(&mut setup.svm, &[solana(add)], &[&owner]);
    let more = [entry(&Address::new_from_array([2; 32]), "more", "wallet")];
    let add = registry_client::add_labels(&owner_address, &owner_address, &owner_address, "", &more).unwrap();
    let refused = send(&mut setup.svm, &[solana(add)], &[&owner]).unwrap_err();
    assert!(refused.is(RegistryError::LabelBookFull), "{refused}");
    let remove =
        registry_client::remove_labels(&owner_address, &owner_address, &owner_address, "", &[spec_address(&first)]);
    let removed = send(&mut setup.svm, &[solana(remove.unwrap())], &[&owner]).unwrap();

    let [added, full, removed] = [Ok(added), full, Ok(removed)]
        .map(|sent| crate::svm::units_consumed(&sent.unwrap().logs, &registry::ID).unwrap());
    println!("MEASURE label book of {MAX_LABELS}: add at the front {added} CU, relabel {full} CU, remove at the front {removed} CU");
}
