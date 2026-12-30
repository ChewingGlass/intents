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
        reviewer: Some(spec_address(&wallet)),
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

const LABELS_REMOVE_INTERFACE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/interfaces/labels/remove.json");
const LABELS_REMOVE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/labels/remove.json");

/// Writes the own book of `owner` with one entry, as a book from before `label` was reserved holds
/// it. No check of the label runs.
fn write_older_book(setup: &mut Setup, owner: &Address, address: &Address, label: &str) -> intents_spec::Address {
    use intents_spec::registry::labels::{KindV1, LabelV1, LabelsHeaderV1, LABELS_DISCRIMINATOR, OWN_BOOK_NAME_HASH};

    let book = registry_client::labels_address(&spec_address(owner), "").unwrap();
    let header = LabelsHeaderV1 {
        authority: spec_address(owner),
        owner: spec_address(owner),
        name_hash: OWN_BOOK_NAME_HASH,
        kind_count: 1,
        ..LabelsHeaderV1::default()
    };
    let mut stored = [0; 30];
    stored[..label.len()].copy_from_slice(label.as_bytes());
    let entry = LabelV1 {
        address: spec_address(address),
        label: stored,
        kind: intents_spec::wire::Index::new(0),
        label_len: label.len() as u8,
    };
    let tail = [bytemuck::bytes_of(&KindV1::new("wallet").unwrap()), bytemuck::bytes_of(&entry)].concat();
    let data =
        [&LABELS_DISCRIMINATOR[..], bytemuck::bytes_of(&header), &(tail.len() as u32).to_le_bytes(), &tail].concat();
    let lamports = setup.svm.minimum_balance_for_rent_exemption(data.len());
    let account = solana_account::Account { lamports, data, owner: registry::ID, executable: false, rent_epoch: 0 };
    setup.svm.set_account(Address::new_from_array(book.0), account).unwrap();

    book
}

/// An older book can hold `my scope`, `my vault` or `Vault <n>` for another address. The registry
/// and every client then print the address in full, so the text that removes the entry verifies, and
/// the owner removes it.
#[test]
fn the_owner_removes_an_older_entry_that_imitates_an_own_label() {
    for label in ["my scope", "my vault", "Vault 2"] {
        removes_an_older_entry(label);
    }
}

fn removes_an_older_entry(label: &str) {
    let mut setup = Setup::for_definition(LABELS_REMOVE_INTERFACE, LABELS_REMOVE).unwrap();
    let wallet = setup.wallet.system_address();
    setup.svm.airdrop(&wallet, SOL).unwrap();
    let other = Address::new_unique();
    let book = write_older_book(&mut setup, &wallet, &other, label);
    let request = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/labels.remove@^1",
            "implementation":"solana.org/intents.labels.remove@^1",
            "inputs":{{"owner":"{wallet}","addresses":["{other}"]}}}}"#
    );
    let documents = setup.published.compile(&request, &setup.payer.pubkey()).unwrap();
    let request = intents_planner::PlanRequest {
        intents: vec![documents.as_intent()],
        labels: Some(book),
        principal: Some(spec_address(&wallet)),
        reviewer: Some(spec_address(&wallet)),
        issued_at: NOW,
        ..documents.request()
    };
    let plan = intents_program_testing::prepare_request(&setup.svm, &request, Vec::new()).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();
    assert!(statement.text.contains(&format!("forget labels of {other} in book of ")), "{label}: {}", statement.text);

    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None).unwrap();
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();

    let data = setup.svm.get_account(&Address::new_from_array(book.0)).unwrap().data;
    let labels = intents_spec::registry::labels::Labels::parse(&data).unwrap();
    assert_eq!(labels.label_of(&spec_address(&other)), None);
}
