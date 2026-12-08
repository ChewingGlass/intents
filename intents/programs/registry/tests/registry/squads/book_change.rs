//! A text that changes the vault's own book moves every lane of the bunker, so no text that the
//! owner signed before the change runs after it (`DESIGN.md`, 4.7).

use anchor_lang::Address;
use anchor_v2_testing::{Keypair, Signer};
use bunker::BunkerError;
use registry::RegistryError;
use sdp_intents_planner::{Plan, PlanRequest};
use sdp_intents_registry_client::{self as registry_client, LabelEntry};
use sdp_intents_spec::AccountRole;
use sdp_intents_squads::VOTE;

use super::*;
use crate::intents::{intent_text, spec_address};

/// Plans `documents` with the vault's own book.
fn labeled_plan(setup: &Setup, documents: &Documents) -> Result<Plan, Failure> {
    let request = PlanRequest { labels: Some(own_book(setup)?), ..documents.request() };

    sdp_intents_program_testing::prepare_request(&setup.svm, &request, Vec::new())
        .map_err(|error| failure(format!("{error:?}")))
}

fn own_book(setup: &Setup) -> Result<sdp_intents_spec::Address, Failure> {
    registry_client::labels_address(&spec_address(&setup.voter), "").map_err(|error| failure(error.to_string()))
}

/// The vault's send of 0.01 SOL to a new address.
fn transfer_plan(setup: &Setup, relayer: &Keypair) -> Result<Plan, Failure> {
    let inputs = format!(
        r#"{{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "10000000" }}"#,
        setup.voter,
        Address::new_unique(),
    );
    let intent = intent_text("token.transfer", "system.token.transfer", &inputs);
    let documents = compile(
        &setup.organization,
        definitions::TOKEN_TRANSFER,
        definitions::SYSTEM_TRANSFER,
        &intent,
        &relayer.pubkey(),
    )?;

    labeled_plan(setup, &documents)
}

/// `labels.<verb>` of the vault's own book, whose rent the vault pays.
fn labels_plan(setup: &Setup, relayer: &Keypair, verb: &str, inputs: &str) -> Result<Plan, Failure> {
    let interface = read(&format!("interfaces/labels.{verb}"))?;
    let implementation = read(&format!("implementations/sdp.labels.{verb}"))?;
    let intent = intent_text(&format!("labels.{verb}"), &format!("sdp.labels.{verb}"), inputs);
    let documents = compile(&setup.organization, &interface, &implementation, &intent, &relayer.pubkey())?
        .with_rent_payer(&setup.voter);

    labeled_plan(setup, &documents)
}

fn add_bob(setup: &Setup, relayer: &Keypair, bob: &Address) -> Result<Plan, Failure> {
    let inputs =
        format!(r#"{{ "owner": "{}", "addresses": ["{bob}"], "labels": ["Bob"], "kinds": ["wallet"] }}"#, setup.voter);

    labels_plan(setup, relayer, "add", &inputs)
}

fn lanes(setup: &Setup, owner: &Keypair) -> Result<[[u8; 32]; 8], Failure> {
    let bunker = bunker_call::addresses(&spec_address(&owner.pubkey())).map_err(failure)?.bunker;
    let account = setup.svm.get_account(&solana(&bunker)).ok_or_else(|| failure("no bunker".to_owned()))?;
    let nonces = bunker_call::nonces(&account.data).ok_or_else(|| failure("no nonces".to_owned()))?;

    Ok(nonces.lanes)
}

/// Signs and sends the bunker's call for `plan` on lane 0.
fn run(setup: &mut Setup, owner: &Keypair, relayer: &Keypair, plan: &Plan) -> Result<(), Failure> {
    let call = bunker_call(setup, plan, owner)?;

    send_signed(setup, owner, relayer, &call, &call.text.clone())
}

/// The owner signs sends on lanes 1 and 2, then adds a label on lane 0. A relabel can make an old
/// text render for another address, so neither send runs after the book changes.
#[test]
fn a_book_change_refuses_the_texts_signed_in_other_lanes() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let waiting = [1, 2].map(|lane| bunker_call_in(&setup, &transfer_plan(&setup, &relayer).unwrap(), &owner, lane));
    let before = lanes(&setup, &owner).unwrap();

    let add = add_bob(&setup, &relayer, &Address::new_unique()).unwrap();
    run(&mut setup, &owner, &relayer, &add).unwrap();

    let after = lanes(&setup, &owner).unwrap();
    assert!(before.iter().zip(&after).all(|(old, new)| old != new));

    for call in waiting {
        let call = call.unwrap();
        let failed = send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap_err();
        assert!(failed.is(BunkerError::StaleNonce), "{failed}");
    }
}

/// `labels.remove` moves every lane too: the bunker follows the book's bytes, not an interface.
#[test]
fn a_label_removal_refuses_the_texts_signed_in_other_lanes() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let bob = Address::new_unique();
    let add = add_bob(&setup, &relayer, &bob).unwrap();
    run(&mut setup, &owner, &relayer, &add).unwrap();

    let waiting = bunker_call_in(&setup, &transfer_plan(&setup, &relayer).unwrap(), &owner, 1).unwrap();
    let inputs = format!(r#"{{ "owner": "{}", "addresses": ["{bob}"] }}"#, setup.voter);
    let remove = labels_plan(&setup, &relayer, "remove", &inputs).unwrap();
    run(&mut setup, &owner, &relayer, &remove).unwrap();

    let failed = send_signed(&mut setup, &owner, &relayer, &waiting, &waiting.text.clone()).unwrap_err();
    assert!(failed.is(BunkerError::StaleNonce), "{failed}");
}

/// A text that leaves the book moves only its own lane, even when the relay passes the book as
/// writable, so a relay cannot cancel the owner's other texts.
#[test]
fn a_span_that_leaves_the_book_moves_only_its_lane() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let waiting = bunker_call_in(&setup, &transfer_plan(&setup, &relayer).unwrap(), &owner, 1).unwrap();
    let before = lanes(&setup, &owner).unwrap();

    let book = own_book(&setup).unwrap();
    let mut call = bunker_call_in(&setup, &transfer_plan(&setup, &relayer).unwrap(), &owner, 0).unwrap();
    let writable = call
        .instructions
        .iter_mut()
        .flat_map(|instruction| instruction.accounts.iter_mut())
        .filter(|meta| meta.address == book)
        .map(|meta| meta.role = AccountRole::Writable)
        .count();
    assert!(writable > 0, "the call names no book");
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();

    let after = lanes(&setup, &owner).unwrap();
    assert_ne!(after[0], before[0]);
    assert_eq!(after[1..], before[1..]);
    send_signed(&mut setup, &owner, &relayer, &waiting, &waiting.text.clone()).unwrap();
}

/// The vault's book changes only by the vault's signature, which only the bunker gives, in a span
/// that moves every lane. Another signer cannot write it.
#[test]
fn only_the_vault_writes_its_book() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let book = solana(&own_book(&setup).unwrap());
    let before = setup.svm.get_account(&book).unwrap().data;

    let relayer_address = spec_address(&relayer.pubkey());
    let entry =
        LabelEntry { address: spec_address(&Address::new_unique()), label: "Bob".into(), kind: "wallet".into() };
    let add =
        registry_client::add_labels(&relayer_address, &relayer_address, &spec_address(&setup.voter), "", &[entry])
            .unwrap();
    let accounts =
        add.accounts.iter().map(|meta| sdp_intents_planner::AccountMeta { address: meta.address, role: meta.role });
    let instruction =
        Instruction { program: registry_client::REGISTRY_PROGRAM, accounts: accounts.collect(), data: add.data };
    let refused = send(&mut setup.svm, &relayer, &[instruction], &[&relayer]).unwrap_err();

    assert!(refused.is(RegistryError::WrongAccount), "{refused}");
    assert_eq!(setup.svm.get_account(&book).unwrap().data, before);
}
