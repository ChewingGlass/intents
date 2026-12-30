//! The heap and the compute units of the main flows, each pinned to a limit.
//!
//! The heap is the smallest heap in KiB in which the transaction lands. The compute pin is the
//! measured value plus about 3 percent. A flow that calls a program with the allocator of
//! `solana-program`, such as Whirlpool or Kamino, measures at least 32 KiB, because that allocator
//! starts at the top of a 32 KiB heap. The fixtures use fixed keys, so a run repeats its numbers.
//! Lower a pin when a change improves a flow. A change that raises a pin states why in its commit.
//! Run `cargo test -p registry --test registry cost_pins -- --nocapture` to print each measurement.
#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "the fixtures panic like the tests that call them, and a measurement prints its result"
)]

use anchor_lang::solana_program::instruction::Instruction;
use anchor_v2_testing::Signer;
use intents_registry_client as registry_client;
use intents_registry_client::LabelEntry;
use intents_spec::registry::checks::{BundleForm, TextChecks};
use intents_spec::wire::DocumentKind;

use crate::chained::with_chain;
use crate::chained_flows::{from_first, stake, swap, swapping_owner, VaultOwner, MIN_SWAPPED};
use crate::check_direct::{direct_transfer, Direct};
use crate::check_render::{render_check_plan, RenderCall, Rendered};
use crate::client::system_program;
use crate::cost::{instructions_cost, plan_cost, Cost};
use crate::fixture::Organization;
use crate::intents::{catalog, report};
use crate::labels::{entry, solana};
use crate::svm::{failure, funded, keypair, send, svm, Failure, SOL};
use crate::vector::guard::pinned_costs as guarded_costs;
use crate::vector::guard_one_step::pinned_costs as schedule_costs;
use crate::vector::scope_size::pinned_costs as scope_costs;
use crate::{squads, verify_static};

/// A limit on one flow. Edit the line of a flow to move its pin.
struct Pin {
    flow: &'static str,
    heap_kib: u32,
    compute_units: u64,
}

const PLAIN_SEND: Pin = Pin { flow: "plain send", heap_kib: 3, compute_units: 15650 };
const ORCA_SWAP: Pin = Pin { flow: "Orca swap", heap_kib: 32, compute_units: 90428 };
const SWAP_THEN_STAKE: Pin = Pin { flow: "chained swap then stake", heap_kib: 32, compute_units: 169309 };
const VAULT_WITHDRAW_DEPOSIT: Pin =
    Pin { flow: "chained Kamino withdraw then deposit", heap_kib: 32, compute_units: 435178 };
const GUARDED_SEND: Pin = Pin { flow: "guarded send, 1 guard", heap_kib: 4, compute_units: 57836 };
const GUARDED_TWO_SENDS: Pin = Pin { flow: "guarded 2 steps, 1 guard", heap_kib: 7, compute_units: 84270 };
const SQUADS_PROPOSE: Pin = Pin { flow: "Squads propose", heap_kib: 9, compute_units: 91579 };
const SQUADS_PROPOSE_SWAP: Pin = Pin { flow: "Squads propose of an Orca swap", heap_kib: 12, compute_units: 121107 };
const SQUADS_APPROVE: Pin = Pin { flow: "Squads approve", heap_kib: 5, compute_units: 40763 };
const SQUADS_EXECUTE: Pin = Pin { flow: "Squads execute", heap_kib: 6, compute_units: 42445 };
const CHECK_RENDER_ONE: Pin = Pin { flow: "check_render_v1, 1 step", heap_kib: 2, compute_units: 12359 };
const CHECK_RENDER_TWO: Pin = Pin { flow: "check_render_v1, 2 steps", heap_kib: 3, compute_units: 24107 };
const CHECK_DIRECT: Pin = Pin { flow: "check_direct_v1", heap_kib: 2, compute_units: 13608 };
const CHECK_DIRECT_RELAYED: Pin = Pin { flow: "check_direct_v1, relayed", heap_kib: 2, compute_units: 14928 };
const DIRECT_OP: Pin = Pin { flow: "Vector direct op", heap_kib: 2, compute_units: 27631 };
const PUBLISH: Pin = Pin { flow: "publish", heap_kib: 1, compute_units: 18443 };
const SCOPE_SEND: Pin = Pin { flow: "send under 16 scope entries", heap_kib: 3, compute_units: 45259 };
const SCOPE_WIDEN: Pin = Pin { flow: "update_scope widen, 16 entries", heap_kib: 2, compute_units: 12676 };
const LARGE_SCOPE_NARROW: Pin = Pin { flow: "update_scope narrow, 128 entries", heap_kib: 3, compute_units: 10774 };
const LARGE_SCOPE_WIDEN: Pin = Pin { flow: "update_scope widen, 128 entries", heap_kib: 2, compute_units: 16372 };
const GUARD_SCHEDULE: Pin = Pin { flow: "guard schedule", heap_kib: 7, compute_units: 89210 };
const GUARD_CANCEL: Pin = Pin { flow: "guard cancel", heap_kib: 7, compute_units: 81723 };
const LABEL_ADD: Pin = Pin { flow: "label add, 16 labels held", heap_kib: 1, compute_units: 7213 };

const DEFAULT_FRAME_KIB: u32 = 32;
const DEFAULT_FRAME_SIZE: u32 = 32 * 1024;
const SCOPE_ENTRIES: usize = 16;
const LARGE_SCOPE_ENTRIES: usize = 128;
const HELD_LABELS: u32 = 16;
const RELAY_FEE: u64 = 5_000;

impl Pin {
    fn holds(&self, cost: Cost) {
        println!("{}: {} KiB heap, {} CU", self.flow, cost.heap_kib, cost.compute_units);

        assert!(
            cost.heap_kib <= self.heap_kib && cost.compute_units <= self.compute_units,
            "{}: measured {} KiB of heap and {} CU. The pins are {} KiB and {} CU. Lower a pin when a change \
             improves the flow. A change that raises a pin states why in its commit.",
            self.flow,
            cost.heap_kib,
            cost.compute_units,
            self.heap_kib,
            self.compute_units,
        );
    }
}

/// A transaction that carries the default frame fails when its heap grows past the frame.
fn lands_in_the_default_frame(flow: &str, cost: Cost) {
    println!(
        "{flow}: {} KiB of the {DEFAULT_FRAME_KIB} KiB default frame, {} KiB of headroom",
        cost.heap_kib,
        DEFAULT_FRAME_KIB.saturating_sub(cost.heap_kib),
    );

    assert!(
        cost.frame_kib <= DEFAULT_FRAME_KIB,
        "{flow}: needs {} KiB of heap, and the planner gives this transaction the default frame of \
         {DEFAULT_FRAME_KIB} KiB. Cut the heap, or ask for a larger frame in the planner.",
        cost.heap_kib,
    );
}

#[test]
fn a_plain_send_stays_within_its_pins() {
    let setup = verify_static::setup(intents_program_testing::definitions::SYSTEM_TRANSFER, true).unwrap();
    let plan = verify_static::plan(&setup, "system.token.transfer", &system_program(), 2 * SOL).unwrap();

    PLAIN_SEND.holds(plan_cost(&setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap());
}

#[test]
fn a_program_recipe_and_a_chained_flow_stay_within_their_pins() {
    let wallets = swapping_owner().unwrap();
    let signers = [&wallets.fee_payer, &wallets.owner];
    let swap_only = wallets.plan(&[&swap(&wallets, MIN_SWAPPED).unwrap()]).unwrap();
    ORCA_SWAP.holds(plan_cost(&wallets.svm, &swap_only, &signers).unwrap());

    let intents = [&swap(&wallets, MIN_SWAPPED).unwrap(), &stake(&wallets, MIN_SWAPPED).unwrap()];
    let plan = wallets.plan(&intents).unwrap();
    let chained = with_chain(&plan, 1, &[from_first(2, 0)]).unwrap();

    SWAP_THEN_STAKE.holds(plan_cost(&wallets.svm, &chained, &signers).unwrap());
}

#[test]
fn a_chained_vault_withdrawal_and_deposit_stay_within_their_pins() {
    let owner = VaultOwner::new().unwrap();
    let plan = owner.withdraw_then_deposit().unwrap();
    let signers = [&owner.wallets.fee_payer, &owner.wallets.owner];

    VAULT_WITHDRAW_DEPOSIT.holds(plan_cost(&owner.wallets.svm, &plan, &signers).unwrap());
}

#[test]
fn a_guarded_send_stays_within_its_pins() {
    let costs = guarded_costs().unwrap();

    GUARDED_SEND.holds(costs.one_step);
    GUARDED_TWO_SENDS.holds(costs.two_steps);
}

#[test]
fn a_nested_squads_vote_stays_within_its_pins() {
    let costs = squads::measure::pinned_costs().unwrap();

    SQUADS_PROPOSE.holds(costs.propose);
    SQUADS_APPROVE.holds(costs.approve);
    SQUADS_EXECUTE.holds(costs.execute);
}

#[test]
fn a_squads_proposal_of_a_large_message_stays_within_its_pins() {
    SQUADS_PROPOSE_SWAP.holds(squads::measure::pinned_large_propose_cost().unwrap());
}

#[test]
fn check_render_stays_within_its_pins() {
    let rendered = Rendered::new();
    let terms = rendered.terms();
    let one = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let two = rendered.setup.bundle_with(&[rendered.step(SOL), rendered.step(2 * SOL)], &terms).unwrap();
    let fee_payer = &rendered.setup.fee_payer;
    let cost_of = |bundle: &intents_planner::Plan| {
        let calls = bundle.transaction.instructions.iter().take(1).collect();
        let call = RenderCall {
            principal: rendered.setup.from.pubkey(),
            accounts: Vec::new(),
            calls,
            form: BundleForm::Steps,
        };
        let plan = render_check_plan(fee_payer, &call, TextChecks::Everything).unwrap();

        plan_cost(&rendered.setup.svm, &plan, &[fee_payer]).unwrap()
    };

    CHECK_RENDER_ONE.holds(cost_of(&one));
    CHECK_RENDER_TWO.holds(cost_of(&two));
}

#[test]
fn check_direct_stays_within_its_pins() {
    let direct = Direct::new(direct_transfer());
    let cost_of = |relay_fee: Option<u64>| {
        let plan = direct.check_plan(&direct.call(relay_fee)).unwrap();

        plan_cost(&direct.setup.svm, &plan, &[&direct.setup.fee_payer]).unwrap()
    };
    let plain = cost_of(None);
    let relayed = cost_of(Some(RELAY_FEE));

    CHECK_DIRECT.holds(plain);
    CHECK_DIRECT_RELAYED.holds(relayed);
    lands_in_the_default_frame(CHECK_DIRECT.flow, plain);
    lands_in_the_default_frame(CHECK_DIRECT_RELAYED.flow, relayed);
    assert_eq!(
        direct.planned().transaction.budget.heap_size,
        DEFAULT_FRAME_SIZE,
        "the planner gives a direct op a frame larger than the default"
    );
}

#[test]
fn a_direct_op_in_a_vector_transaction_stays_within_its_pins() {
    let direct = crate::vector::pinned_direct_op_cost().unwrap();

    DIRECT_OP.holds(direct.cost);
    lands_in_the_default_frame(DIRECT_OP.flow, direct.cost);
    assert_eq!(direct.planned_heap_size, DEFAULT_FRAME_SIZE, "the planner gives a direct op a larger frame");
}

#[test]
fn a_publish_stays_within_its_pins() {
    let mut svm = svm().unwrap();
    let organization = Organization::create(&mut svm, "solana.org").unwrap();
    let mut catalog = catalog(&organization);
    let transfer =
        catalog.compile_interface(intents_program_testing::definitions::TOKEN_TRANSFER).map_err(report).unwrap();
    let transfer = transfer.clone();
    let system =
        catalog.compile_implementation(intents_program_testing::definitions::SYSTEM_TRANSFER).map_err(report).unwrap();
    let system = system.clone();
    organization.publish(&mut svm, &transfer.id.name, &transfer.bytes, None).unwrap();
    let transfer_index = organization.index(DocumentKind::Interface, &transfer.id.name);
    let authority = &organization.authority;

    let call = organization.publish_call(&mut svm, authority, &system.id.name, &system.bytes, Some(transfer_index));

    PUBLISH.holds(instructions_cost(&svm, &[call.unwrap().instruction], &[authority]).unwrap());
}

#[test]
fn a_scope_update_stays_within_its_pins() {
    let costs = scope_costs(SCOPE_ENTRIES).unwrap();

    SCOPE_SEND.holds(costs.send);
    SCOPE_WIDEN.holds(costs.widen);

    let large = scope_costs(LARGE_SCOPE_ENTRIES).unwrap();
    LARGE_SCOPE_NARROW.holds(large.narrow);
    LARGE_SCOPE_WIDEN.holds(large.widen);
}

#[test]
fn a_guard_schedule_and_cancel_stay_within_their_pins() {
    let costs = schedule_costs().unwrap();

    GUARD_SCHEDULE.holds(costs.schedule);
    GUARD_CANCEL.holds(costs.cancel);
}

#[test]
fn a_label_add_stays_within_its_pins() {
    let mut svm = svm().unwrap();
    let user = funded(&mut svm, SOL).unwrap();
    let adding = |entries: &[LabelEntry]| -> Result<Instruction, Failure> {
        let address = crate::intents::spec_address(&user.pubkey());
        let add = registry_client::add_labels(&address, &address, &address, "", entries);

        add.map(solana).map_err(|error| failure(error.to_string()))
    };
    let held: Vec<LabelEntry> =
        (0..HELD_LABELS).map(|at| entry(&keypair().pubkey(), &format!("Label {at:02}"), "mint")).collect();
    send(&mut svm, &[adding(&held).unwrap()], &[&user]).unwrap();
    let next = adding(&[entry(&keypair().pubkey(), "Label next", "mint")]).unwrap();

    LABEL_ADD.holds(instructions_cost(&svm, &[next], &[&user]).unwrap());
}
