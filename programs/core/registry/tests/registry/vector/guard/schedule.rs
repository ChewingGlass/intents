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

/// Cancels the schedule of a 1 SOL send in a plain transaction that `signer` signs.
fn cancel(guarded: &mut Guarded, signer: &Keypair) -> Result<TransactionMetadata, Failure> {
    let wallet = guarded.setup.wallet.system_address();
    let counter = counter_address(&guarded.scope.key, &wallet);
    let action = guarded.stated_send(SOL)?;
    let instruction = guard_ix(
        [
            AccountMeta::new(signer.pubkey(), true),
            AccountMeta::new_readonly(guarded.scope.key, false),
            AccountMeta::new(wallet, false),
            AccountMeta::new(counter, false),
        ],
        &anchor_lang::InstructionData::data(&scope_guard::instruction::Cancel { action }),
    );

    send(&mut guarded.setup.svm, &[instruction], &[signer])
}

const DELAY: u32 = 2;
const HALF_SOL: u64 = 500_000_000;

/// The scope authority cancels a schedule without a text of the wallet, and the counter returns
/// the schedule's rent to the wallet.
#[test]
fn the_scope_authority_cancels_a_schedule_and_its_rent_returns_to_the_wallet() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let action = delayed_send(&mut guarded, DELAY).unwrap();
    let wallet = guarded.setup.wallet.system_address();
    let counter = counter_address(&guarded.scope.key, &wallet);
    let empty = guarded.setup.svm.get_account(&counter).unwrap();
    schedule(&mut guarded, &action).unwrap();
    let scheduled = guarded.setup.svm.get_account(&counter).unwrap();
    assert!(scheduled.data.len() > empty.data.len() && scheduled.lamports > empty.lamports);

    let before = lamports(&guarded.setup.svm, &wallet);
    let admin = guarded.scope.admin.insecure_clone();
    cancel(&mut guarded, &admin).unwrap();
    assert_eq!(guarded.setup.svm.get_account(&counter).unwrap().data.len(), empty.data.len());
    assert_eq!(lamports(&guarded.setup.svm, &wallet) - before, scheduled.lamports - empty.lamports);

    guarded.advance_seconds(i64::from(DELAY));
    let refused = guarded.send_sol(SOL, None).unwrap_err();
    assert!(refused.is(scope_guard::GuardError::Delay), "{refused}");
    let missing = cancel(&mut guarded, &admin).unwrap_err();
    assert!(missing.is(scope_guard::GuardError::NotScheduled), "{missing}");
}

#[test]
fn only_the_scope_authority_or_the_wallet_cancels_a_schedule() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let action = delayed_send(&mut guarded, DELAY).unwrap();
    schedule(&mut guarded, &action).unwrap();
    let other = Keypair::new_from_array([0x61; 32]);
    guarded.setup.svm.airdrop(&other.pubkey(), SOL).unwrap();
    let refused = cancel(&mut guarded, &other).unwrap_err();
    assert!(refused.is(scope_guard::GuardError::NotCanceller), "{refused}");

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
