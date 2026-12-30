use scope_guard::state::counter_address;

use super::*;

const WITHDRAW: &str =
    include_str!("../../../../../../../definitions/solana.org/compiled/implementations/vector/account/withdraw.json");

/// Delays a send by `delay`, and answers the schedule's action and digest of a 1 SOL send.
fn delayed_send(guarded: &mut Guarded, delay: u32) -> Result<(String, Address), Failure> {
    let scheduled = (guarded.send_action(SOL), guarded.send_digest(SOL)?);
    let interface = guarded.send_interface()?;
    guarded.set_rules(&[cap(Address::default(), 3 * SOL)], &[timing(&interface, delay, 0)?])?;

    Ok(scheduled)
}

fn cancel(guarded: &mut Guarded, signer: &Keypair, digest: Address) -> Result<TransactionMetadata, Failure> {
    let wallet = guarded.setup.wallet.system_address();
    let counter = counter_address(&guarded.scope.key, &wallet);
    let instruction = guard_ix(
        [
            AccountMeta::new(signer.pubkey(), true),
            AccountMeta::new_readonly(guarded.scope.key, false),
            AccountMeta::new(counter, false),
        ],
        &anchor_lang::InstructionData::data(&scope_guard::instruction::Cancel { digest: digest.to_bytes() }),
    );

    send(&mut guarded.setup.svm, &[instruction], &[signer])
}

const WINDOW: u32 = 10;
const DELAY: u32 = 2;
const HALF_SOL: u64 = 500_000_000;

fn schedule_for(guarded: &mut Guarded, action: &str) -> Result<TransactionMetadata, Failure> {
    use crate::fixture::DocumentTarget;
    use crate::intents::{catalog, intent_text, report as compile_error};
    use intents_spec::wire::DocumentKind;

    let setup = &mut guarded.setup;
    let organization = &setup.published.organization;
    let mut compiled = catalog(organization);
    compiled.compile_interface(definitions::TOKEN_TRANSFER).map_err(compile_error)?;
    compiled.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(compile_error)?;
    let interface = compiled
        .compile_interface(include_str!("schedule-window-interface.json"))
        .map_err(compile_error)?
        .bytes
        .clone();
    let implementation = compiled
        .compile_implementation(include_str!("schedule-window-guard.json"))
        .map_err(compile_error)?
        .bytes
        .clone();
    let interface_index = organization.index(DocumentKind::Interface, "test.scheduleWindow");
    let implementation_index = organization.index(DocumentKind::Implementation, "test.scheduleWindowGuard");
    if setup.svm.get_account(&interface_index).is_none() {
        organization.publish_head(&mut setup.svm, "test.scheduleWindow", &interface)?;
        organization.publish(&mut setup.svm, "test.scheduleWindowGuard", &implementation, Some(interface_index))?;
        let version = DocumentTarget::of(&implementation)?.version;
        let approval = organization.approval(&interface_index, &implementation_index);
        organization.approve(&mut setup.svm, &approval, &version)?;
    }

    let wallet = setup.wallet.system_address();
    let scope = guarded.scope.key;
    let inputs = format!(r#"{{"wallet":"{wallet}","scope":"{scope}","action":{action},"windowSeconds":{WINDOW}}}"#);
    let request = intent_text("test.scheduleWindow", "test.scheduleWindowGuard", &inputs);
    let compiled = compiled.compile_intent(&request).map_err(compile_error)?;
    let documents = Documents::from_compiled(compiled, &setup.payer.pubkey());
    let plan = setup.planned(&[&documents], None)?;
    let transaction = setup.signed(&plan, None)?;

    send(&mut setup.svm, &transaction, &[&setup.payer])
}

#[test]
fn a_schedule_before_its_expiry_runs_the_delayed_interface() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let (action, _) = delayed_send(&mut guarded, DELAY).unwrap();
    schedule_for(&mut guarded, &action).unwrap();

    guarded.advance_seconds(i64::from(WINDOW) - 1);
    guarded.send_sol(SOL, None).unwrap();
}

#[test]
fn an_expired_schedule_cannot_run_and_the_same_digest_schedules_again() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let (action, _) = delayed_send(&mut guarded, DELAY).unwrap();
    schedule_for(&mut guarded, &action).unwrap();
    let live = schedule_for(&mut guarded, &action).unwrap_err();
    assert!(live.is(scope_guard::GuardError::AlreadyScheduled), "{live}");

    guarded.advance_seconds(i64::from(WINDOW));
    let expired = guarded.send_sol(SOL, None).unwrap_err();
    assert!(expired.is(scope_guard::GuardError::Delay), "{expired}");

    schedule_for(&mut guarded, &action).unwrap();
    guarded.advance_seconds(i64::from(DELAY));
    guarded.send_sol(SOL, None).unwrap();
}

#[test]
fn an_expired_schedule_frees_its_slot_in_a_full_table() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let (action, _) = delayed_send(&mut guarded, DELAY).unwrap();
    let full_table = u8::try_from(scope_guard::state::MAX_SCHEDULED).unwrap();
    (1..=u64::from(full_table)).for_each(|lamports| {
        let other = guarded.send_action(lamports);
        schedule_for(&mut guarded, &other).unwrap();
    });
    let full = schedule_for(&mut guarded, &action).unwrap_err();
    assert!(full.is(scope_guard::GuardError::ScheduleFull), "{full}");

    guarded.advance_seconds(i64::from(WINDOW));
    schedule_for(&mut guarded, &action).unwrap();
    guarded.advance_seconds(i64::from(DELAY));
    guarded.send_sol(SOL, None).unwrap();
}

#[test]
fn a_cancelled_schedule_cannot_run_the_delayed_interface() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let (action, digest) = delayed_send(&mut guarded, DELAY).unwrap();
    schedule_for(&mut guarded, &action).unwrap();
    let admin = guarded.scope.admin.insecure_clone();
    cancel(&mut guarded, &admin, digest).unwrap();

    guarded.advance_seconds(i64::from(DELAY));
    let refused = guarded.send_sol(SOL, None).unwrap_err();
    assert!(refused.is(scope_guard::GuardError::Delay), "{refused}");
    let missing = cancel(&mut guarded, &admin, digest).unwrap_err();
    assert!(missing.is(scope_guard::GuardError::NotScheduled), "{missing}");
}

#[test]
fn only_the_scope_authority_cancels_a_schedule() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let (action, digest) = delayed_send(&mut guarded, DELAY).unwrap();
    schedule_for(&mut guarded, &action).unwrap();
    let other = Keypair::new_from_array([0x61; 32]);
    guarded.setup.svm.airdrop(&other.pubkey(), SOL).unwrap();
    let refused = cancel(&mut guarded, &other, digest).unwrap_err();
    assert!(refused.is(scope_guard::GuardError::NotScopeAuthority), "{refused}");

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
