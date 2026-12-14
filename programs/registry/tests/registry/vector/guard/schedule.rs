use scope_guard::state::{counter_address, TimingRule};

use super::*;

const WITHDRAW: &str =
    include_str!("../../../../../../definitions/chewing.glass/implementations/vector/account/withdraw.json");

fn digest_of(seed: u8) -> Address {
    Address::new_from_array([seed; 32])
}

fn delayed_send_digest(guarded: &mut Guarded, delay: u32) -> Result<Address, Failure> {
    let wallet = guarded.setup.wallet.system_address();
    let plan = guarded.setup.plan("system.token.transfer", wallet, Address::default(), SOL)?;
    let planned = plan.intents.first().ok_or_else(|| failure("missing intent".into()))?;
    let intent = Intent::parse(&planned.intent).map_err(|error| failure(format!("{error:?}")))?;
    let timing = TimingRule {
        interface: scope_guard::interface_key(intent.interface()),
        delay: PodU32::new(delay),
        cooldown: PodU32::new(0),
    };
    guarded.set_rules(&[cap(Address::default(), 3 * SOL)], &[timing])?;

    Ok(Address::new_from_array(solana_sha256_hasher::hash(&planned.intent).to_bytes()))
}

fn cancel(guarded: &mut Guarded, signer: &Keypair, digest: Address) -> Result<TransactionMetadata, Failure> {
    let wallet = guarded.setup.wallet.system_address();
    let counter = counter_address(&guarded.scope.key, &wallet).0;
    let instruction = guard_ix(
        [
            AccountMeta::new(signer.pubkey(), true),
            AccountMeta::new_readonly(guarded.scope.key, false),
            AccountMeta::new(counter, false),
        ],
        &[scope_guard::CANCEL.as_slice(), digest.as_ref()].concat(),
    );

    send(&mut guarded.setup.svm, &[instruction], &[signer])
}

const WINDOW: u32 = 10;
const DELAY: u32 = 2;
const HALF_SOL: u64 = 500_000_000;

fn schedule_for(guarded: &mut Guarded, digest: Address) -> Result<TransactionMetadata, Failure> {
    use crate::fixture::DocumentTarget;
    use crate::intents::{catalog, intent_text, report as compile_error};
    use sdp_intents_program_testing::Documents;
    use sdp_intents_spec::wire::DocumentKind;

    let setup = &mut guarded.setup;
    let organization = &setup.published.organization;
    let mut compiled = catalog(organization);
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
    let inputs = format!(r#"{{"wallet":"{wallet}","scope":"{scope}","digest":"{digest}","windowSeconds":{WINDOW}}}"#);
    let request = intent_text("test.scheduleWindow", "test.scheduleWindowGuard", &inputs);
    let compiled = compiled.compile_intent(&request).map_err(compile_error)?;
    let documents = Documents::from_compiled(compiled, &setup.payer.pubkey());
    let plan = prepare(&setup.svm, &documents).map_err(|error| failure(format!("{error:?}")))?;
    let transaction = setup.signed(&plan, None)?;

    send(&mut setup.svm, &transaction, &[&setup.payer])
}

#[test]
fn a_schedule_before_its_expiry_runs_the_delayed_interface() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let digest = delayed_send_digest(&mut guarded, DELAY).unwrap();
    schedule_for(&mut guarded, digest).unwrap();

    guarded.advance_seconds(i64::from(WINDOW) - 1);
    guarded.send_sol(SOL, None).unwrap();
}

#[test]
fn an_expired_schedule_cannot_run_and_the_same_digest_schedules_again() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let digest = delayed_send_digest(&mut guarded, DELAY).unwrap();
    schedule_for(&mut guarded, digest).unwrap();
    let live = schedule_for(&mut guarded, digest).unwrap_err();
    assert!(live.error.contains("AccountAlreadyInitialized"), "{live}");

    guarded.advance_seconds(i64::from(WINDOW));
    let expired = guarded.send_sol(SOL, None).unwrap_err();
    assert!(expired.is(scope_guard::GuardError::Delay), "{expired}");

    schedule_for(&mut guarded, digest).unwrap();
    guarded.advance_seconds(i64::from(DELAY));
    guarded.send_sol(SOL, None).unwrap();
}

#[test]
fn an_expired_schedule_frees_its_slot_for_a_ninth_digest() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let digest = delayed_send_digest(&mut guarded, DELAY).unwrap();
    (1..=8).for_each(|seed| {
        schedule_for(&mut guarded, digest_of(seed)).unwrap();
    });
    let full = schedule_for(&mut guarded, digest).unwrap_err();
    assert!(full.error.contains("AccountDataTooSmall"), "{full}");

    guarded.advance_seconds(i64::from(WINDOW));
    schedule_for(&mut guarded, digest).unwrap();
    guarded.advance_seconds(i64::from(DELAY));
    guarded.send_sol(SOL, None).unwrap();
}

#[test]
fn a_cancelled_schedule_cannot_run_the_delayed_interface() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let digest = delayed_send_digest(&mut guarded, DELAY).unwrap();
    schedule_for(&mut guarded, digest).unwrap();
    let admin = guarded.scope.admin.insecure_clone();
    cancel(&mut guarded, &admin, digest).unwrap();

    guarded.advance_seconds(i64::from(DELAY));
    let refused = guarded.send_sol(SOL, None).unwrap_err();
    assert!(refused.is(scope_guard::GuardError::Delay), "{refused}");
    let missing = cancel(&mut guarded, &admin, digest).unwrap_err();
    assert!(missing.error.contains("InvalidArgument"), "{missing}");
}

#[test]
fn only_the_scope_authority_cancels_a_schedule() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let digest = delayed_send_digest(&mut guarded, DELAY).unwrap();
    schedule_for(&mut guarded, digest).unwrap();
    let other = Keypair::new_from_array([0x61; 32]);
    guarded.setup.svm.airdrop(&other.pubkey(), SOL).unwrap();
    let refused = cancel(&mut guarded, &other, digest).unwrap_err();
    assert!(refused.error.contains("MissingRequiredSignature"), "{refused}");

    guarded.advance_seconds(i64::from(DELAY));
    guarded.send_sol(SOL, None).unwrap();
}

#[test]
fn a_vector_withdrawal_above_rent_counts_against_the_breaker_cap() {
    let mut guarded = Guarded::for_definition(definitions::TOKEN_TRANSFER, WITHDRAW).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let vector = guarded.setup.wallet.address();
    guarded.setup.svm.airdrop(&vector, 3 * SOL).unwrap();
    let before = lamports(&guarded.setup.svm, &vector);

    let over = guarded.withdraw(SOL + 1).unwrap_err();
    assert!(over.is(scope_guard::GuardError::SpendLimit), "{over}");
    assert_eq!(lamports(&guarded.setup.svm, &vector), before);

    guarded.withdraw(HALF_SOL).unwrap();
    assert_eq!(lamports(&guarded.setup.svm, &vector), before - HALF_SOL);
}

impl Guarded {
    fn withdraw(&mut self, lamports: u64) -> Result<TransactionMetadata, Failure> {
        let vector = self.setup.wallet.address();
        let plan = self.setup.plan("vector.account.withdraw", vector, Address::default(), lamports)?;
        let signed = self.setup.signed(&plan, None)?;

        send(&mut self.setup.svm, &signed, &[&self.setup.payer])
    }
}
