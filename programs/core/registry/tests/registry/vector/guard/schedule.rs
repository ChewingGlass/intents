use scope_guard::state::counter_address;

use super::*;

const WITHDRAW: &str =
    include_str!("../../../../../../../definitions/solana.org/compiled/implementations/vector/account/withdraw.json");

/// Delays a send by `delay`, and answers the `guard.schedule` action of a 1 SOL send.
fn delayed_send(guarded: &mut Guarded, delay: u32) -> Result<String, Failure> {
    let action = guarded.send_action(SOL);
    let interface = guarded.send_interface()?;
    guarded.set_rules(&[cap(Address::default(), 3 * SOL)], &[timing(&interface, delay, 0)?])?;

    Ok(action)
}

/// The registry's cancel of the schedule of a 1 SOL send, with the executor unsigned, for a plain
/// transaction that `signer` signs.
fn unsigned_cancel(guarded: &Guarded, signer: &Keypair) -> Result<Instruction, Failure> {
    let wallet = guarded.setup.wallet.system_address();
    let counter = counter_address(&guarded.scope.key, &wallet);
    let target = crate::client::GuardCounter { scope: guarded.scope.key, wallet, counter };
    let mut instruction = crate::client::guard_cancel(&target, &signer.pubkey(), guarded.stated_send(SOL)?);
    if let Some(executor) = instruction.accounts.get_mut(1) {
        executor.is_signer = false;
    }

    Ok(instruction)
}

const DELAY: u32 = 2;
const HALF_SOL: u64 = 500_000_000;

/// Only `execute` signs as the guard's executor, so the scope authority cannot cancel a schedule in a
/// plain transaction, through the registry or at the guard. The schedule still runs after its wait.
#[test]
fn a_cancel_outside_execute_is_refused() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let action = delayed_send(&mut guarded, DELAY).unwrap();
    schedule(&mut guarded, &action).unwrap();
    let admin = guarded.scope.admin.insecure_clone();

    let through_registry = unsigned_cancel(&guarded, &admin).unwrap();
    let refused = send(&mut guarded.setup.svm, std::slice::from_ref(&through_registry), &[&admin]).unwrap_err();
    assert!(refused.error.contains("MissingRequiredSignature"), "{refused}");

    let mut direct = through_registry;
    direct.program_id = scope_guard::ID;
    direct.data = anchor_lang::InstructionData::data(&scope_guard::instruction::Cancel {
        action: guarded.stated_send(SOL).unwrap(),
    });
    direct.accounts.remove(0);
    let refused = send(&mut guarded.setup.svm, &[direct], &[&admin]).unwrap_err();
    assert!(refused.error.contains("MissingRequiredSignature"), "{refused}");

    guarded.advance_seconds(i64::from(DELAY));
    guarded.send_sol(SOL, None).unwrap();
}

/// A schedule of one wallet lets no other wallet run the same action, because each wallet's
/// schedules sit in its own counter.
#[test]
fn a_schedule_runs_only_for_its_own_wallet() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let action = delayed_send(&mut guarded, DELAY).unwrap();
    let wallet = guarded.setup.wallet.system_address();
    let elsewhere = counter_address(&guarded.scope.key, &Address::new_unique());
    schedule(&mut guarded, &action).unwrap();

    assert!(guarded.setup.svm.get_account(&elsewhere).is_none());
    assert_ne!(counter_address(&guarded.scope.key, &wallet), elsewhere);
    guarded.advance_seconds(i64::from(DELAY));
    guarded.send_sol(SOL, None).unwrap();
}

/// `check_direct_v1` runs no hook, so a guarded scope refuses a direct op that writes an account of
/// the principal or of the authority. `Withdraw` writes the Vector account.
#[test]
fn a_guarded_wallet_cannot_withdraw_as_a_direct_op() {
    let mut guarded = Guarded::for_definition(definitions::TOKEN_TRANSFER, WITHDRAW).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let vector = guarded.setup.wallet.address();
    guarded.setup.svm.airdrop(&vector, 3 * SOL).unwrap();
    let before = lamports(&guarded.setup.svm, &vector);

    let refused = guarded.withdraw(HALF_SOL).unwrap_err();
    assert_eq!(refused.error, verify_error(registry::RegistryError::GuardedDirect), "{refused}");
    assert_eq!(lamports(&guarded.setup.svm, &vector), before);
}

impl Guarded {
    fn withdraw(&mut self, lamports: u64) -> Result<TransactionMetadata, Failure> {
        let vector = self.setup.wallet.address();
        let plan = self.setup.plan("vector.account.withdraw", vector, Address::default(), lamports)?;
        let signed = self.setup.signed(&plan, None)?;

        send(&mut self.setup.svm, &signed, &[&self.setup.payer])
    }
}
