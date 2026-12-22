//! The compute and the size of the Squads paths that `DESIGN.md` (4.7.1) states. Run with
//! `cargo test -p registry --test registry measure -- --ignored --nocapture`.

use anchor_v2_testing::litesvm::types::TransactionMetadata;
use anchor_v2_testing::{Keypair, Signer};
use intents_squads::{ALL_PERMISSIONS, EXECUTE, INITIATE, VOTE};

use super::checked::Compact;
use super::*;
use crate::svm::send_plan;

#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn report(path: &str, plan: &Plan, sent: &TransactionMetadata) -> Result<(), Failure> {
    let size = intents_program_testing::v1_size(&plan.transaction).map_err(failure)?;
    let max_cpi_accounts =
        intents_program_testing::built(plan).iter().map(|instruction| instruction.accounts.len()).max().unwrap_or(0);
    println!(
        "MEASURE {path}: {} CU, {size} bytes, {max_cpi_accounts} accounts in the largest call",
        sent.compute_units_consumed
    );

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
    let propose = propose_transfer(&setup, &member.pubkey(), Transfer::Static, &ProposalOptions::default()).unwrap();
    let sent = send_plan(&mut setup.svm, &propose, &[&member]).unwrap();
    report("squads propose of a 1 SOL transfer", &propose, &sent).unwrap();

    for (vote, name) in [(Vote::Approve, "approve"), (Vote::Execute, "execute")] {
        let plan = vote_plan(&setup, vote, NEXT_INDEX, &member.pubkey()).unwrap();
        let sent = send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
        report(&format!("squads {name} of a stored 1 SOL transfer"), &plan, &sent).unwrap();
    }
}

#[test]
#[ignore]
fn measure_squads_execute_with_a_lookup_table() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let plain = propose_plan(&setup, &member.pubkey()).unwrap();
    let programs = [solana(&intents_spec::Address(squads_builder::ID.to_bytes())), Address::default(), registry::ID];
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
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/{interface}@^1",
                 "implementation": "chewing.glass/{implementation}@^1",
                 "inputs": {{ "member": "{}", "multisig": "{}", "transactionIndex": "{NEXT_INDEX}"{inputs} }} }}"#,
            setup.voter, setup.multisig,
        );
        let documents =
            compile(&setup.organization, &interface_text, &implementation_text, &intent, &member.pubkey()).unwrap();

        intents_program_testing::prepare(&setup.svm, &documents).unwrap()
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
