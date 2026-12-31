//! A new wallet opens with one signed text that labels the wallet and its own scope in its own book.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the helpers panic like the tests that call them"
)]

use intents_registry_client as registry_client;
use intents_spec::registry::labels::Labels;
use registry::RegistryError;

use super::*;

pub(super) const OPEN_INTERFACE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/interfaces/bunker/open.json");
pub(super) const OPEN: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/bunker/open.json");

/// The book after the open: the header, the kinds `wallet` and `scope`, and two entries.
/// `LABEL_BOOK_BYTES` of `packages/intents-client/src/open-bunker.ts` funds this size.
const OPENED_BOOK_LEN: usize = 304;

/// An entry of the wallet's own book, as the registry stores it.
#[derive(Debug, PartialEq, Eq)]
struct StoredLabel {
    address: intents_spec::Address,
    label: String,
    kind: String,
}

/// The plan of `bunker.open` that names the wallet `name` and its own scope `scope_name`.
fn open_plan(setup: &Setup, name: &str, scope_name: &str) -> Result<Plan, Failure> {
    let wallet = setup.wallet.system_address();
    let request = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/bunker.open@^2",
            "implementation":"solana.org/intents.bunker.open@^2",
            "inputs":{{"owner":"{wallet}","name":"{name}","scopeName":"{scope_name}"}}}}"#
    );
    let documents = setup.published.compile(&request, &setup.payer.pubkey())?;

    setup.planned(&[&documents], None)
}

/// Signs the text of `plan` as the owner and sends it.
fn land(setup: &mut Setup, plan: &Plan) -> Result<(), Failure> {
    let statement = setup.prepare(plan, None)?;
    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None)?;

    send(&mut setup.svm, &transaction, &[&setup.payer]).map(|_| ())
}

fn book_address(setup: &Setup) -> Address {
    let owner = spec_address(&setup.wallet.system_address());

    Address::new_from_array(registry_client::labels_address(&owner, "").unwrap().0)
}

/// The entries of the wallet's own book, or `None` when the registry holds no book yet.
fn stored_labels(setup: &Setup) -> Option<Vec<StoredLabel>> {
    let data = setup.svm.get_account(&book_address(setup))?.data;
    let labels = Labels::parse(&data).unwrap();
    let entries = labels.entries.iter().map(|entry| StoredLabel {
        address: entry.address,
        label: entry.label().unwrap().to_owned(),
        kind: labels.kind(entry).unwrap().to_owned(),
    });

    Some(entries.collect())
}

fn opened_setup() -> Setup {
    let mut setup = Setup::for_definition(OPEN_INTERFACE, OPEN).unwrap();
    setup.svm.airdrop(&setup.wallet.system_address(), SOL).unwrap();

    setup
}

#[test]
fn opening_a_bunker_writes_its_name_and_its_scope_name_into_its_own_book() {
    let mut setup = opened_setup();
    let wallet = setup.wallet.system_address();
    let plan = open_plan(&setup, "Bunker 0", "Bunker 0 scope").unwrap();
    let statement = setup.prepare(&plan, None).unwrap();

    println!("{}", statement.text);
    let open = format!(
        "open bunker {wallet} as \"Bunker 0\" and label its scope as \"Bunker 0 scope\", where both names are public on-chain"
    );
    assert!(statement.text.contains(&open), "{}", statement.text);
    land(&mut setup, &plan).unwrap();

    let scope = registry_client::own_scope_address(&spec_address(&wallet)).unwrap();
    let mut expected = [
        StoredLabel { address: spec_address(&wallet), label: "Bunker 0".into(), kind: "wallet".into() },
        StoredLabel { address: scope, label: "Bunker 0 scope".into(), kind: "scope".into() },
    ];
    expected.sort_by_key(|entry| entry.address.0);
    assert_eq!(stored_labels(&setup).unwrap(), expected);
    assert_eq!(setup.svm.get_account(&book_address(&setup)).unwrap().data.len(), OPENED_BOOK_LEN);
}

/// The registry derives the scope that the open labels from the owner, so no instruction data of
/// the transaction states it. The one place that names the scope is the account that `execute`
/// checks as the principal's own scope. Another address there is refused, and nothing is written.
#[test]
fn an_open_that_passes_another_scope_is_refused() {
    let mut setup = opened_setup();
    let wallet = setup.wallet.system_address();
    let plan = open_plan(&setup, "Bunker 0", "Bunker 0 scope").unwrap();
    let scope = registry_client::own_scope_address(&spec_address(&wallet)).unwrap();
    let instructions = &plan.transaction.instructions;
    assert!(!instructions.iter().any(|instruction| instruction.data.windows(32).any(|window| window == scope.0)));

    let other = spec_address(&Address::new_unique());
    let mut tampered = plan.clone();
    let metas = tampered.transaction.instructions.iter_mut().flat_map(|instruction| instruction.accounts.iter_mut());
    let mut replaced = 0;
    for meta in metas.filter(|meta| meta.address == scope) {
        meta.address = other;
        replaced += 1;
    }
    assert_eq!(replaced, 1);

    let refused = land(&mut setup, &tampered).unwrap_err();
    assert!(refused.is(RegistryError::ScopeMissing), "{refused}");
    assert_eq!(stored_labels(&setup), None);
}

/// A book holds each label once in any case, so a scope name that reads as the bunker's name fails
/// the open, and nothing is written.
#[test]
fn an_open_whose_scope_name_reads_as_the_bunker_name_fails_with_label_taken() {
    let mut setup = opened_setup();
    let failed = open_plan(&setup, "Bunker 0", "bunker 0").and_then(|plan| land(&mut setup, &plan));

    let failure = failed.unwrap_err();
    assert!(failure.is(RegistryError::LabelTaken), "{failure}");
    assert_eq!(stored_labels(&setup), None);
}
