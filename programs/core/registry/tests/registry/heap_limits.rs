//! The largest bundles that land in the default heap frame of 32 KiB, by the count of their steps,
//! and the frame that the planner gives a bundle. Run the measurements with
//! `cargo test -p registry --test registry heap_limits -- --ignored --nocapture`.
#![allow(clippy::print_stdout, reason = "a measurement prints its result")]

use anchor_v2_testing::{Keypair, Signer};
use intents_planner::Plan;
use intents_planner::DEFAULT_HEAP_SIZE;
use intents_program_testing::{budget_instructions, definitions, prepare_intents, Documents};

use crate::chained_flows::{self, Wallets};
use crate::client::system_program;
use crate::cost::{plan_cost, Cost};
use crate::execute::Transfer;
use crate::svm::{failure, send_plan, Failure};

/// More steps than any bundle of these kinds holds in one transaction.
const MOST_STEPS: usize = 24;

fn line(kind: &str, steps: usize, cost: &Result<Cost, Failure>) -> String {
    match cost {
        Ok(cost) => format!(
            "MEASURE {kind}, {steps} steps: {} KiB heap, {} KiB frame, {} CU",
            cost.heap_kib, cost.frame_kib, cost.compute_units
        ),
        Err(failed) => format!("MEASURE {kind}, {steps} steps: fails: {}", failed.error),
    }
}

/// Prints the cost of each count of steps from 1, up to the first count that fails.
fn measure_until_failure(kind: &str, cost_of: impl Fn(usize) -> Result<Cost, Failure>) {
    for steps in 1..=MOST_STEPS {
        let cost = cost_of(steps);
        println!("{}", line(kind, steps, &cost));

        if cost.is_err() {
            break;
        }
    }
}

/// The plan of `steps` transfers of `implementation` from `transfer.from`, as the planner plans it.
fn transfers(transfer: &Transfer, implementation: &str, steps: usize) -> Result<Plan, Failure> {
    let text = transfer.intent(implementation, &system_program(), 1_000_000);
    let documents = transfer.published.compile(&text, &transfer.fee_payer.pubkey())?;
    let intents: Vec<&Documents> = std::iter::repeat_n(&documents, steps).collect();

    prepare_intents(&transfer.svm, &intents).map_err(|error| failure(error.to_string()))
}

fn transfer_cost(implementation: &'static str, name: &str, steps: usize) -> Result<Cost, Failure> {
    let transfer = Transfer::new(implementation)?;
    let plan = transfers(&transfer, name, steps)?;

    plan_cost(&transfer.svm, &plan, &[&transfer.fee_payer, &transfer.from])
}

#[test]
#[ignore]
fn measure_static_steps() {
    measure_until_failure("static System transfer", |steps| {
        transfer_cost(definitions::SYSTEM_TRANSFER, "system.token.transfer", steps)
    });
}

#[test]
#[ignore]
fn measure_program_recipe_steps() {
    measure_until_failure("test-builder transfer", |steps| {
        transfer_cost(crate::execute::TEST_BUILDER_TRANSFER, "test-builder-transfer", steps)
    });
}

#[test]
#[ignore]
fn measure_guarded_static_steps() {
    measure_until_failure("guarded System transfer", crate::vector::guard::guarded_sends_cost);
}

fn wallet_cost(wallets: &Wallets, intents: &[&Documents]) -> Result<Cost, Failure> {
    let plan = wallets.plan(intents)?;

    plan_cost(&wallets.svm, &plan, &[&wallets.fee_payer, &wallets.owner])
}

#[test]
#[ignore]
fn measure_orca_swap_steps() {
    measure_until_failure("Orca swap", |steps| {
        let wallets = chained_flows::swapping_owner()?;
        let swap = chained_flows::swap_of(&wallets, chained_flows::USDC_UNIT, 1)?;

        wallet_cost(&wallets, &std::iter::repeat_n(&swap, steps).collect::<Vec<_>>())
    });
}

#[test]
#[ignore]
fn measure_vault_withdrawal_steps() {
    measure_until_failure("Kamino vault withdrawal", |steps| {
        let owner = chained_flows::VaultOwner::new()?;
        let withdrawal = owner.withdrawal_of(chained_flows::USDC_UNIT)?;

        wallet_cost(&owner.wallets, &std::iter::repeat_n(&withdrawal, steps).collect::<Vec<_>>())
    });
}

/// An Orca swap and a liquid stake, then `transfers` SOL transfers.
#[test]
#[ignore]
fn measure_mixed_steps() {
    measure_until_failure("swap, stake, then transfers", |steps| {
        let wallets = chained_flows::swapping_owner()?;
        let swap = chained_flows::swap_of(&wallets, chained_flows::USDC_UNIT, 1)?;
        let stake = chained_flows::stake(&wallets, chained_flows::MIN_SWAPPED)?;
        let receiver = Keypair::new();
        let send = chained_flows::sol_transfer(&wallets, &receiver.pubkey(), 1_000_000)?;
        let mut intents = vec![&swap, &stake];
        intents.extend(std::iter::repeat_n(&send, steps.saturating_sub(2)));

        wallet_cost(&wallets, &intents[..steps.max(1).min(intents.len())])
    });
}

const REQUEST_HEAP_FRAME: u8 = 1;

/// Five Orca swaps run out of the default frame, so the planner plans them in 64 KiB, and they land
/// there. In the default frame the registry writes past its heap.
#[test]
fn a_bundle_that_runs_out_of_the_default_frame_plans_a_larger_one_and_lands() {
    let wallets = chained_flows::swapping_owner().unwrap();
    let swap = chained_flows::swap_of(&wallets, chained_flows::USDC_UNIT, 1).unwrap();
    let plan = wallets.plan(&std::iter::repeat_n(&swap, 5).collect::<Vec<_>>()).unwrap();
    let signers = [&wallets.fee_payer, &wallets.owner];
    assert_eq!(plan.transaction.budget.heap_size, 64 * 1024);
    assert!(plan.transaction.budget.requests_larger_heap());

    let mut in_default_frame = plan.clone();
    in_default_frame.transaction.budget.heap_size = DEFAULT_HEAP_SIZE;
    let failed = send_plan(&mut wallets.svm.clone(), &in_default_frame, &signers).unwrap_err();
    assert!(failed.error.contains("ProgramFailedToComplete"), "{}", failed.error);

    send_plan(&mut wallets.svm.clone(), &plan, &signers).unwrap();
}

/// A plan that runs in the default frame requests none: its legacy prefix holds no
/// `RequestHeapFrame`, and its v1 message no heap size.
#[test]
fn a_plan_in_the_default_frame_requests_no_heap_frame() {
    let transfer = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let mut plan = transfers(&transfer, "system.token.transfer", 2).unwrap();
    assert_eq!(plan.transaction.budget.heap_size, DEFAULT_HEAP_SIZE);

    let prefix = budget_instructions(plan.transaction.budget);
    assert!(prefix.iter().all(|instruction| instruction.data.first() != Some(&REQUEST_HEAP_FRAME)));
    let message = intents_message::v1_message(&plan.transaction, Default::default()).unwrap();
    assert_eq!(message.config.heap_size, None);

    let mut svm = transfer.svm.clone();
    send_plan(&mut svm, &plan, &[&transfer.fee_payer, &transfer.from]).unwrap();
    plan.transaction.budget.heap_size = 64 * 1024;
    assert_eq!(budget_instructions(plan.transaction.budget).len(), prefix.len() + 1);
}
