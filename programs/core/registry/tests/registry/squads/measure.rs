//! The compute and the size of the Squads paths that `DESIGN.md` (4.7.1) states. Run with
//! `cargo test -p registry --test registry measure -- --ignored --nocapture`.

use std::collections::BTreeSet;

use anchor_v2_testing::litesvm::types::TransactionMetadata;
use anchor_v2_testing::{Keypair, Signer};
use intents_squads::{ALL_PERMISSIONS, EXECUTE, INITIATE, VOTE};
use solana_clock::Clock;

use super::batch::{token_options, TokenSend, RELAY_FEE, TRANSACTION_LIMIT};
use super::checked::Compact;
use super::kamino::{load_lend, Move, AMOUNT, USDC_LEND};
use super::release::{propose_release_with, release_setup};
use super::vector_member::{Member, Scoping};
use super::*;
use crate::cost::{plan_cost, Cost};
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

/// What a member's proposal of a 1 SOL transfer costs, and what the approval and the execution of the
/// stored transfer cost. The registry compares the nested `execute` in each.
pub(crate) struct NestedCosts {
    pub(crate) propose: Cost,
    pub(crate) approve: Cost,
    pub(crate) execute: Cost,
}

pub(crate) fn pinned_costs() -> Result<NestedCosts, Failure> {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS)?;
    let propose = propose_transfer(&setup, &member.pubkey(), Transfer::Static, &ProposalOptions::default())?;
    let proposed = plan_cost(&setup.svm, &propose, &[&member])?;
    send_plan(&mut setup.svm, &propose, &[&member])?;

    let approve = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey())?;
    let approved = plan_cost(&setup.svm, &approve, &[&member])?;
    send_plan(&mut setup.svm, &approve, &[&member])?;

    let execute = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey())?;
    let executed = plan_cost(&setup.svm, &execute, &[&member])?;

    Ok(NestedCosts { propose: proposed, approve: approved, execute: executed })
}

/// What a member's proposal of an Orca swap costs. Its stored message is the largest of the
/// measured proposals.
pub(crate) fn pinned_large_propose_cost() -> Result<Cost, Failure> {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS)?;
    let propose = Stored::OrcaSwap.propose(&mut setup, &member.pubkey())?;

    plan_cost(&setup.svm, &propose, &[&member])
}

#[test]
#[ignore]
#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn measure_the_proposal_of_each_stored_kind() {
    for stored in Stored::ALL {
        let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
        let propose = stored.propose(&mut setup, &member.pubkey()).unwrap();
        let message = intents_program_testing::built(&propose).iter().map(|call| call.data.len()).max().unwrap_or(0);
        let cost = plan_cost(&setup.svm, &propose, &[&member]).unwrap();

        println!("MEASURE propose {stored:?}: {message} bytes in the largest call, {cost:?}");
    }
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
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/{interface}@^1",
                 "implementation": "solana.org/{implementation}@^1",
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

/// What a measured proposal stores.
#[derive(Clone, Copy, Debug)]
enum Stored {
    SolSend,
    TokenSend,
    OrcaSwap,
    KaminoDeposit,
    Release,
}

impl Stored {
    const ALL: [Self; 5] = [Self::SolSend, Self::TokenSend, Self::OrcaSwap, Self::KaminoDeposit, Self::Release];

    /// A pool's fixture sets its own clock, which is outside the window that the member signs. So the
    /// clock goes back after it.
    fn propose(self, setup: &mut Setup, fee_payer: &Address) -> Result<Plan, Failure> {
        let vault = setup.vault;
        let options = ProposalOptions { registry_rent_payer: Some(*fee_payer), ..token_options(setup) };

        match self {
            Self::SolSend => propose_transfer(setup, fee_payer, Transfer::Static, &options),
            Self::TokenSend => {
                let mut catalog = catalog(&setup.organization);
                catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(crate::intents::report)?;
                catalog.compile_implementation(definitions::SPL_TOKEN_TRANSFER).map_err(crate::intents::report)?;
                let send = TokenSend::funded(setup)?.text(setup);

                propose(setup, catalog, &send, fee_payer, &options)
            }
            Self::OrcaSwap => {
                let clock = setup.svm.get_sysvar::<Clock>();
                let catalog = crate::orca::fund_swap(&mut setup.svm, &setup.organization, &vault)?;
                setup.svm.set_sysvar(&clock);
                let swap = stated_text("token.swap", "orca.whirlpools.swap", &crate::orca::swap_inputs(&vault));

                propose(setup, catalog, &swap, fee_payer, &options)
            }
            Self::KaminoDeposit => {
                let clock = setup.svm.get_sysvar::<Clock>();
                load_lend(setup, &USDC_LEND)?;
                setup.svm.set_sysvar(&clock);
                let deposit = USDC_LEND.stated(Move::Deposit, &vault, AMOUNT);

                propose(setup, USDC_LEND.catalog(&setup.organization, Move::Deposit)?, &deposit, fee_payer, &options)
            }
            Self::Release => {
                let release = release_setup(setup)?;

                propose_release_with(setup, &release, fee_payer, &options)
            }
        }
    }
}

/// The votes of a relayed Vector member on each kind of proposal.
#[test]
#[ignore]
fn measure_the_votes_of_a_vector_member() {
    for stored in Stored::ALL {
        measure_votes("Ed25519", Scoping::Open, stored).unwrap();
        measure_votes("ML-DSA-44", Scoping::MlDsa44, stored).unwrap();
    }
}

fn measure_votes(scheme: &str, scoping: Scoping, stored: Stored) -> Result<(), Failure> {
    let mut member = Member::new(scoping)?;
    let fee_payer = member.payer().pubkey();
    let plan = stored.propose(&mut member.squads, &fee_payer)?;
    member.land(&plan)?;
    member.pay_relay_fee(Some(RELAY_FEE));

    for vote in [Vote::Approve, Vote::Execute] {
        measure_vote(&mut member, vote, &format!("{scheme} {stored:?} {}", vote.verb()))?;
    }

    Ok(())
}

#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn measure_vote(member: &mut Member, vote: Vote, path: &str) -> Result<(), Failure> {
    let plan = member.vote_plan(vote, NEXT_INDEX)?;
    let text_bytes = member.text(&plan)?.len();
    let instructions = member.signed(&plan)?;
    let size = crate::vector::sizes(&member.payer(), &instructions).map_err(failure)?.transaction;
    let addresses: BTreeSet<_> = instructions
        .iter()
        .flat_map(|instruction| instruction.accounts.iter().map(|meta| meta.pubkey).chain([instruction.program_id]))
        .collect();
    let sent = member.send(&instructions)?;
    println!(
        "MEASURE {path}: {} CU, {size} bytes of {TRANSACTION_LIMIT}, {} addresses, {text_bytes} text bytes",
        sent.compute_units_consumed,
        addresses.len()
    );

    Ok(())
}
