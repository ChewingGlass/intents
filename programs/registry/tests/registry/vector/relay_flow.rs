//! A flow pays the relay fee once, after the `end_intent` of its last step. Each other placement of
//! the fee fails, and the gateway (`vector_fee`) refuses the shapes that it can see.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "the helpers panic like the tests that call them")]

use sdp_intents_check_call::relay_payer::{vector_fee, RELAY_COMPUTE_UNIT_LIMIT};
use sdp_intents_planner::{AccountMeta as PlannedMeta, Instruction as PlannedCall, Transaction};

use super::host::{programs, relay_call, relay_transaction, send_decoded};
use super::*;

const RELAY_FEE: u64 = 1_000;
const NETWORK_FEE: u64 = 5_000;

fn relay_fee() -> Option<NonZeroU64> {
    NonZeroU64::new(RELAY_FEE)
}

fn gateway(setup: &Setup, transaction: &Transaction) -> Result<u64, &'static str> {
    vector_fee(transaction, programs(setup), &spec_address(&setup.payer.pubkey()))
}

/// A system wallet with 3 SOL and a plan that sends 1 SOL from it, twice.
fn two_sends() -> (Setup, Vec<Plan>) {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let wallet = setup.wallet.system_address();
    setup.svm.airdrop(&wallet, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", wallet, Address::default(), SOL).unwrap();

    (setup, vec![plan.clone(), plan])
}

/// The calls of a Vector `Passthrough`, in Vector's encoding: the signer accounts, then each call.
fn calls_of(passthrough: &PlannedCall) -> Vec<PlannedCall> {
    let mut data = &passthrough.data[4..];
    let mut accounts = &passthrough.accounts[2..];
    (0..passthrough.data[3])
        .map(|_| {
            let count = usize::from(data[0]);
            let len = usize::from(u16::from_le_bytes([data[1], data[2]]));
            let (program, rest) = accounts.split_first().unwrap();
            let call = PlannedCall {
                program: program.address,
                accounts: rest[..count].to_vec(),
                data: data[3..3 + len].to_vec(),
            };
            data = &data[3 + len..];
            accounts = &rest[count..];

            call
        })
        .collect()
}

fn with_calls(passthrough: &PlannedCall, calls: &[PlannedCall]) -> PlannedCall {
    let readonly = |address| PlannedMeta { address, role: sdp_intents_spec::AccountRole::Readonly };
    let encoded = calls.iter().flat_map(|call| {
        [
            &[u8::try_from(call.accounts.len()).unwrap()][..],
            &u16::try_from(call.data.len()).unwrap().to_le_bytes(),
            &call.data,
        ]
        .concat()
    });
    let accounts = calls.iter().flat_map(|call| [readonly(call.program)].into_iter().chain(call.accounts.clone()));

    PlannedCall {
        program: passthrough.program,
        accounts: passthrough.accounts[..2].iter().copied().chain(accounts).collect(),
        data: [&passthrough.data[..3], &[u8::try_from(calls.len()).unwrap()], &encoded.collect::<Vec<_>>()].concat(),
    }
}

/// The `Passthrough` instructions of `transaction`, in order.
fn passthrough_positions(setup: &Setup, transaction: &Transaction) -> Vec<usize> {
    let core = programs(setup).core;

    (0..transaction.instructions.len())
        .filter(|index| transaction.instructions[*index].program == core)
        .skip(1)
        .collect()
}

/// Moves the payment call from the last `Passthrough` to the end of the `Passthrough` at `target`.
fn move_payment(setup: &Setup, transaction: &mut Transaction, target: usize, keep_in_last: bool) {
    let positions = passthrough_positions(setup, transaction);
    let last = *positions.last().unwrap();
    let mut calls = calls_of(&transaction.instructions[last]);
    let payment = if keep_in_last { calls.last().cloned().unwrap() } else { calls.pop().unwrap() };
    transaction.instructions[last] = with_calls(&transaction.instructions[last], &calls);

    let mut target_calls = calls_of(&transaction.instructions[target]);
    target_calls.push(payment);
    transaction.instructions[target] = with_calls(&transaction.instructions[target], &target_calls);
}

fn failed_verify(transaction: &Transaction, error: &str) -> String {
    let verify = transaction.instructions.iter().take_while(|ix| ix.is_budget()).count();

    format!("InstructionError({verify}, {error})")
}

#[test]
fn a_relayed_flow_pays_the_fee_once_after_its_last_step() {
    let (mut setup, plans) = two_sends();
    let relayer = setup.payer.pubkey();
    let wallet = setup.wallet.system_address();
    let call = relay_call(&setup, &plans, relay_fee()).unwrap();
    assert!(call.text.starts_with("Flow\n"), "{}", call.text);
    assert_eq!(call.text.matches("\nRelay: ").count(), 1, "{}", call.text);
    assert!(call.text.contains("\n\nRelay: 0.000001 SOL to "), "{}", call.text);

    let transaction = relay_transaction(&setup, &call, 0, |_| {}).unwrap();
    assert_eq!(gateway(&setup, &transaction), Ok(RELAY_FEE));
    let payer = spec_address(&relayer);
    let pays_relayer = |ix: &PlannedCall| {
        calls_of(ix).iter().any(|call| call.accounts.get(1).is_some_and(|meta| meta.address == payer))
    };
    let positions = passthrough_positions(&setup, &transaction);
    let paying: Vec<bool> = positions.iter().map(|at| pays_relayer(&transaction.instructions[*at])).collect();
    assert_eq!(paying, [false, true]);

    let (before, recipient_before) = (lamports(&setup.svm, &relayer), lamports(&setup.svm, &setup.recipient));
    let landed = send_decoded(&mut setup, &transaction).unwrap();
    assert!(landed.compute_units_consumed < u64::from(RELAY_COMPUTE_UNIT_LIMIT), "{}", landed.compute_units_consumed);
    assert_eq!(lamports(&setup.svm, &wallet), SOL - RELAY_FEE);
    assert_eq!(lamports(&setup.svm, &setup.recipient) - recipient_before, 2 * SOL);
    assert_eq!(before + RELAY_FEE - lamports(&setup.svm, &relayer), NETWORK_FEE);
}

#[test]
fn the_client_flow_lands_with_the_fee_after_its_last_step() {
    let (mut setup, plans) = two_sends();
    let relayer = setup.payer.pubkey();
    let wallet = setup.wallet.system_address();
    let statement = setup.prepare_flow_with_relay(&plans, relay_fee()).unwrap();
    assert_eq!(statement.text.matches("\nRelay: ").count(), 1, "{}", statement.text);

    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None).unwrap();
    let before = lamports(&setup.svm, &relayer);
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &wallet), SOL - RELAY_FEE);
    assert_eq!(lamports(&setup.svm, &relayer) + NETWORK_FEE, before + RELAY_FEE);
}

#[test]
fn a_fee_on_a_step_that_is_not_the_last_fails() {
    let (mut setup, plans) = two_sends();
    let call = relay_call(&setup, &plans, relay_fee()).unwrap();
    let first = passthrough_positions(&setup, &call.transaction)[0];
    let transaction = relay_transaction(&setup, &call, 0, |tx| move_payment(&setup, tx, first, false)).unwrap();
    assert_eq!(gateway(&setup, &transaction), Err("the relay payer appears inside the primary span"));

    let failed = send_decoded(&mut setup, &transaction).unwrap_err();
    assert_eq!(failed.error, failed_verify(&transaction, "InvalidInstructionData"), "{failed}");
    assert_eq!(lamports(&setup.svm, &setup.wallet.system_address()), 3 * SOL);
}

#[test]
fn a_second_fee_fails() {
    let (mut setup, plans) = two_sends();
    let call = relay_call(&setup, &plans, relay_fee()).unwrap();
    let positions = passthrough_positions(&setup, &call.transaction);
    let twice_over_steps =
        relay_transaction(&setup, &call, 0, |tx| move_payment(&setup, tx, positions[0], true)).unwrap();
    assert_eq!(gateway(&setup, &twice_over_steps), Err("the relay payer appears inside the primary span"));
    let failed = send_decoded(&mut setup, &twice_over_steps).unwrap_err();
    assert_eq!(failed.error, failed_verify(&twice_over_steps, "InvalidInstructionData"), "{failed}");

    let last = positions[1];
    let twice_in_step = relay_transaction(&setup, &call, 0, |tx| move_payment(&setup, tx, last, true)).unwrap();
    assert_eq!(gateway(&setup, &twice_in_step), Err("the relay payer appears inside the primary span"));
    let failed = send_decoded(&mut setup, &twice_in_step).unwrap_err();
    assert_eq!(failed.error, failed_verify(&twice_in_step, "InvalidInstructionData"), "{failed}");
    assert_eq!(lamports(&setup.svm, &setup.wallet.system_address()), 3 * SOL);
}

#[test]
fn a_fee_without_the_relay_line_in_the_signed_text_fails() {
    let (mut setup, plans) = two_sends();
    let unpaid = relay_call(&setup, &plans, None).unwrap();
    assert!(!unpaid.text.contains("Relay:"), "{}", unpaid.text);
    let paid = relay_call(&setup, &plans, relay_fee()).unwrap();
    let payment = calls_of(paid.transaction.instructions.last().unwrap()).pop().unwrap();
    let transaction = relay_transaction(&setup, &unpaid, 0, |tx| {
        let last = tx.instructions.last_mut().unwrap();
        let mut calls = calls_of(last);
        calls.push(payment);
        *last = with_calls(last, &calls);
    })
    .unwrap();
    assert_eq!(gateway(&setup, &transaction), Ok(RELAY_FEE));

    let failed = send_decoded(&mut setup, &transaction).unwrap_err();
    let wrong_signature = format!("{:?}", anchor_lang::Error::from(VectorTextError::WrongSignature));
    assert_eq!(failed.error, failed_verify(&transaction, &wrong_signature), "{failed}");
}
