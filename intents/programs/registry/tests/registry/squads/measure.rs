//! The compute and the size of the Squads and bunker paths that `DESIGN.md` (4.7.1) states. Run with
//! `cargo test -p registry --test registry measure -- --ignored --nocapture`.

use anchor_v2_testing::litesvm::types::TransactionMetadata;
use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_squads::{ALL_PERMISSIONS, EXECUTE, INITIATE, VOTE};

use super::checked::Compact;
use super::*;
use crate::svm::send_plan;

#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn report(path: &str, plan: &Plan, sent: &TransactionMetadata) -> Result<(), Failure> {
    let size = sdp_intents_program_testing::v1_size(&plan.transaction).map_err(failure)?;
    println!("MEASURE {path}: {} CU, {size} bytes", sent.compute_units_consumed);

    Ok(())
}

fn proposed_and_approved(setup: &mut Setup, member: &Keypair, options: &ProposalOptions) -> Result<(), Failure> {
    let plan = propose_transfer(setup, &member.pubkey(), Transfer::Static, options)?;
    send_plan(&mut setup.svm, &plan, &[member])?;
    let approve = vote_plan(setup, Vote::Approve, NEXT_INDEX, &member.pubkey())?;
    send_plan(&mut setup.svm, &approve, &[member]).map(drop)
}

#[test]
#[ignore]
fn measure_squads_execute_of_a_stored_transfer() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    proposed_and_approved(&mut setup, &member, &ProposalOptions::default()).unwrap();

    let execute = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey()).unwrap();
    let sent = send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    report("squads execute of a stored 1 SOL transfer", &execute, &sent).unwrap();
}

#[test]
#[ignore]
fn measure_squads_execute_with_a_lookup_table() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let plain = propose_plan(&setup, &member.pubkey()).unwrap();
    let programs =
        [solana(&sdp_intents_spec::Address(squads_builder::ID.to_bytes())), Address::default(), registry::ID];
    let loadable: Vec<Address> = Compact::of_plan(&plain)
        .unwrap()
        .keys()
        .iter()
        .filter(|key| !key.role.signer())
        .map(|key| solana(&key.address))
        .filter(|address| !programs.contains(address))
        .collect();
    let table = Address::new_unique();
    super::lookup::set_table_of(&mut setup, &table, &loadable).unwrap();
    let options = ProposalOptions { lookup_tables: vec![table], ..ProposalOptions::default() };
    proposed_and_approved(&mut setup, &member, &options).unwrap();

    let execute = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey()).unwrap();
    let sent = send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    report("squads execute with a lookup table", &execute, &sent).unwrap();
}

#[test]
#[ignore]
fn measure_add_member_propose_and_execute() {
    let (mut setup, member) = keypair_setup(INITIATE | VOTE | EXECUTE).unwrap();
    let joining = Address::new_unique();
    let inputs = format!(r#", "newMember": "{joining}", "permissions": 2"#);
    let plan = |setup: &Setup, interface: &str, implementation: &str, inputs: &str| {
        let interface_text = read(&format!("interfaces/{interface}")).unwrap();
        let implementation_text = read(&format!("implementations/{implementation}")).unwrap();
        let intent = format!(
            r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/{interface}@^1",
                 "implementation": "chewing.glass/{implementation}@^1",
                 "inputs": {{ "member": "{}", "multisig": "{}", "transactionIndex": "{NEXT_INDEX}"{inputs} }} }}"#,
            setup.voter, setup.multisig,
        );
        let documents =
            compile(&setup.organization, &interface_text, &implementation_text, &intent, &member.pubkey()).unwrap();

        sdp_intents_program_testing::prepare(&setup.svm, &documents).unwrap()
    };

    let propose = plan(&setup, "multisig.proposeAddMember", "squads.v4.proposeAddMember", &inputs);
    let sent = send_plan(&mut setup.svm, &propose, &[&member]).unwrap();
    report("add-member propose", &propose, &sent).unwrap();
    let approve = plan(&setup, "multisig.approveConfig", "squads.v4.approveConfig", "");
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    let execute = plan(&setup, "multisig.executeConfig", "squads.v4.executeConfig", "");
    let sent = send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    report("add-member execute", &execute, &sent).unwrap();
}

/// A bunker's owner sends 1 SOL from the vault, relayed by a fee payer.
#[test]
#[ignore]
fn measure_bunker_send() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let vault = setup.voter;
    setup.svm.airdrop(&vault, 2 * SOL).unwrap();
    let to = Address::new_unique();
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/token.transfer@^1",
             "implementation": "chewing.glass/system.token.transfer@^1",
             "inputs": {{ "from": "{vault}", "to": "{to}", "mint": "11111111111111111111111111111111", "amount": "{SOL}" }} }}"#
    );
    let documents = compile(
        &setup.organization,
        definitions::TOKEN_TRANSFER,
        definitions::SYSTEM_TRANSFER,
        &intent,
        &relayer.pubkey(),
    )
    .unwrap();
    let plan = prepare_for_voter(&setup, &documents, &[], &[]).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let signature: [u8; 64] = owner.sign_message(call.text.as_bytes()).into();
    let transaction = bunker_call::signed_transaction(
        &call,
        &bunker_call::TextSignature::ed25519_text(&signature),
        &spec_address(&relayer.pubkey()),
    )
    .unwrap();
    let size = sdp_intents_program_testing::v1_size(&transaction).unwrap();
    let sent = sdp_intents_program_testing::send_instructions(
        &mut setup.svm,
        &spec_address(&relayer.pubkey()),
        &transaction.instructions,
        &[&relayer],
    )
    .unwrap();
    assert_eq!(lamports(&setup.svm, &to), SOL);
    println!("MEASURE bunker send: {} CU, {size} bytes", sent.compute_units_consumed);
}
