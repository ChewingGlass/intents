//! The compute units of the scope guard's hooks. The registry calls both hooks around each guarded
//! span, so every guarded intent pays for them. Each bound is the cost of the hook as a pinocchio
//! program, rounded up, so the Anchor program costs no more.

use super::*;

/// The units of each scope guard call in `logs`, in the order that the calls returned.
fn hook_units(logs: &[String]) -> Vec<u64> {
    let prefix = format!("Program {} consumed ", scope_guard::ID);

    logs.iter().filter_map(|line| line.strip_prefix(&prefix)?.split_once(' ')?.0.parse().ok()).collect()
}

#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn report(name: &str, sent: &TransactionMetadata) -> Vec<u64> {
    let units = hook_units(&sent.logs);
    let listed = units.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
    println!("scope guard hooks, {name}: {listed} CU");

    units
}

#[test]
fn the_hooks_of_a_sol_send_stay_inside_their_budget() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let sent = guarded.send_sol(500_000_000, None).unwrap();

    let units = report("system.token.transfer", &sent);
    assert!(matches!(units.as_slice(), [before, after] if *before <= 3_700 && *after <= 2_080), "{units:?}");
}

#[test]
fn the_hooks_of_a_usdc_send_stay_inside_their_budget() {
    let mut guarded = Guarded::new(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let mint = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
    guarded.set_rules(&[cap(mint, 2_000_000)], &[]).unwrap();
    let setup = &mut guarded.setup;
    let owner = setup.wallet.system_address();
    let recipient = setup.recipient;
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &associated_token_account(&owner, &mint), &mint, &owner, 5_000_000).unwrap();
    set_token_account(&mut setup.svm, &associated_token_account(&recipient, &mint), &mint, &recipient, 0).unwrap();
    let plan = setup.plan("splToken.transfer", owner, mint, 1_000_000).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();
    let sent = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();

    let units = report("splToken.transfer", &sent);
    assert!(matches!(units.as_slice(), [before, after] if *before <= 4_650 && *after <= 3_520), "{units:?}");
}
