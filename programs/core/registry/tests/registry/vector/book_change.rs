//! A text that writes the wallet's own label book needs the main nonce. A relabel can make an
//! older text render for another address, so a lane text must never write the book, and a book
//! change must move the main nonce that every lane text includes.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    reason = "the helpers panic like the tests that call them"
)]

use intents_registry_client::{self as registry_client, LabelEntry};

use super::*;

const LABELS_ADD_INTERFACE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/interfaces/labels/add.json");
const LABELS_ADD: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/labels/add.json");

fn label_bob(setup: &Setup) -> Result<Plan, Failure> {
    let wallet = setup.wallet.system_address();
    let bob = Address::new_unique();
    let request = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/labels.add@^1",
            "implementation":"solana.org/intents.labels.add@^1",
            "inputs":{{"owner":"{wallet}","addresses":["{bob}"],"labels":["Bob"],"kinds":["wallet"]}}}}"#
    );
    let documents = setup.published.compile(&request, &setup.payer.pubkey())?;

    setup.planned(&[&documents], None)
}

/// The system wallet pays the rent of the book.
fn book_setup() -> Result<Setup, Failure> {
    let mut setup = Setup::for_definition(LABELS_ADD_INTERFACE, LABELS_ADD)?;
    setup.svm.airdrop(&setup.wallet.system_address(), SOL).map_err(|error| failure(format!("{error:?}")))?;

    Ok(setup)
}

#[test]
fn a_lane_text_cannot_write_the_wallets_own_book() {
    let mut setup = book_setup().unwrap();
    let lane = initialize_lane(&mut setup, &Keypair::new()).unwrap();
    let plan = label_bob(&setup).unwrap();
    let transaction = setup.signed_at(&plan, None, Some(&lane)).unwrap();

    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();

    assert_eq!(failed.error, verify_error(VectorTextError::LaneWritesOwnBook), "{failed}");
}

#[test]
fn the_main_nonce_signs_a_book_change_and_stales_the_lane_texts() {
    let mut setup = book_setup().unwrap();
    let lane = initialize_lane(&mut setup, &Keypair::new()).unwrap();
    let plan = label_bob(&setup).unwrap();
    let waiting = setup.signed_at(&plan, None, Some(&lane)).unwrap();
    let book_owner = spec_address(&setup.wallet.system_address());
    let book = registry_client::labels_address(&book_owner, "").unwrap();
    let main = setup.signed(&plan, None).unwrap();

    send(&mut setup.svm, &main, &[&setup.payer]).unwrap();
    assert!(setup.svm.get_account(&Address::new_from_array(book.0)).is_some());

    let failed = send(&mut setup.svm, &waiting, &[&setup.payer]).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::LaneWritesOwnBook), "{failed}");
}

/// The registry checks the text of a flow before any step runs, so the second step cannot print the
/// label that the first step adds. Each step prints the wallet by its own label.
#[test]
fn a_flow_that_labels_the_wallet_prints_its_own_label_in_each_step() {
    let mut setup = book_setup().unwrap();
    let wallet = setup.wallet.system_address();
    let [label_wallet, label_bob] = [(wallet, "Savings"), (Address::new_unique(), "Bob")].map(|(address, label)| {
        let request = format!(
            r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/labels.add@^1",
                "implementation":"solana.org/intents.labels.add@^1",
                "inputs":{{"owner":"{wallet}","addresses":["{address}"],"labels":["{label}"],"kinds":["wallet"]}}}}"#
        );

        setup.published.compile(&request, &setup.payer.pubkey()).unwrap().with_rent_payer(&wallet)
    });
    let book = registry_client::labels_address(&spec_address(&wallet), "").unwrap();
    let request = intents_planner::PlanRequest {
        intents: vec![label_wallet.as_intent(), label_bob.as_intent()],
        labels: Some(book),
        principal: Some(spec_address(&wallet)),
        issued_at: NOW,
        ..label_wallet.request()
    };
    let plan = intents_program_testing::prepare_request(&setup.svm, &request, Vec::new()).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();
    let own_book = statement.text.lines().filter(|line| line.contains(" in book of \"my vault\", "));
    assert_eq!(own_book.count(), 2, "{}", statement.text);
    assert!(!statement.text.contains("of Savings"), "{}", statement.text);

    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None).unwrap();

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
}

#[test]
fn only_the_wallet_writes_its_book() {
    let mut setup = book_setup().unwrap();
    let relayer = setup.payer.pubkey();
    let relayer_address = spec_address(&relayer);
    let owner = spec_address(&setup.wallet.system_address());
    let book = Address::new_from_array(registry_client::labels_address(&owner, "").unwrap().0);
    let entry =
        LabelEntry { address: spec_address(&Address::new_unique()), label: "Bob".into(), kind: "wallet".into() };
    let add = registry_client::add_labels(&relayer_address, &relayer_address, &owner, "", &[entry]).unwrap();
    let accounts = add.accounts.iter().map(|meta| AccountMeta {
        pubkey: Address::new_from_array(meta.address.0),
        is_signer: meta.role.signer(),
        is_writable: meta.role.writable(),
    });
    let instruction = Instruction { program_id: registry::ID, accounts: accounts.collect(), data: add.data };

    let refused = send(&mut setup.svm, &[instruction], &[&setup.payer]).unwrap_err();

    assert!(refused.is(ProgramError::IllegalOwner), "{refused}");
    assert!(setup.svm.get_account(&book).is_none());
}
