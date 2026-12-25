//! Tests of a cancel: a `Verify` of the cancel text and an `Advance` of one nonce, with nothing that
//! runs as the wallet.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_spec::registry::scope::ScopeLock;
use intents_vector_text::{Cluster, VectorTextError};
use registry::{RegistryError, ScopeUpdate};

use intents_check_call::relay_payer::{vector_fee, RELAY_BUDGET};
use intents_check_call::vector::{bind_message, CancelPayment, SignatureSlot};
use intents_planner::{fee_only_execute, scope_reads, AccountMap, FeeOnlyWindow, Transaction};

use super::host::{as_relayed, programs, send_decoded};
use super::scope::{install, Scopes};
use super::*;

/// A cancel before the owner signs its text.
struct CancelTransaction {
    call: VectorTransaction,
    verifier: Address,
}

impl CancelTransaction {
    fn text(&self) -> &str {
        &self.call.text.signed
    }

    /// The instructions that `send` lands, with `signature` in `Verify` unless a buffer holds it.
    fn instructions(&self, signature: &[u8]) -> Vec<Instruction> {
        let transaction = self.call.signed_transaction(signature).unwrap();

        bound(Transaction { budget: BUDGET, ..transaction }, &self.verifier, &self.call.nonce).unwrap()
    }
}

/// The cancel of `lane`, or of the main nonce, which pays `relay` to the fee payer through an
/// `execute` with no step when it is set.
fn service_call(
    setup: &Setup,
    lane: Option<&Address>,
    relay: Option<u64>,
    signature: SignatureSlot,
) -> VectorTransaction {
    let vector = setup.wallet.address();
    let account = setup.svm.get_account(&vector).unwrap();
    let wallet =
        VectorWallet::read(setup.programs(), spec_address(&vector), spec_address(&account.owner), &account.data)
            .unwrap();
    let lane = lane.map(|address| setup.lane(address).unwrap());
    let relay_fee = relay.and_then(NonZeroU64::new);
    let execute = relay_fee.map(|fee| fee_only(setup, fee));
    let payment = match &execute {
        Some(execute) => CancelPayment::Relayed(execute),
        None => CancelPayment::FeePayer(spec_address(&setup.payer.pubkey())),
    };
    let terms = VectorTerms {
        cluster: Cluster::Localnet,
        signature,
        issued_at: NOW,
        now: NOW,
        maximum_age: MessageAge::DEFAULT,
        relay_fee,
        lane,
    };

    VectorTransaction::cancel(&wallet, &terms, payment).unwrap()
}

/// The `execute` with no step that pays `fee` from the system wallet to the fee payer, with the
/// scope accounts that the planner reads for it.
fn fee_only(setup: &Setup, fee: NonZeroU64) -> intents_planner::Instruction {
    let system = spec_address(&setup.wallet.system_address());
    let mut chain = AccountMap::default();
    for _ in 0..2 {
        let scopes = scope_reads(&chain, &[system]).unwrap();
        let fetched = scopes.iter().map(|address| intents_program_testing::fetch(&setup.svm, address)).collect();
        chain.insert_fetched(&scopes, fetched);
    }

    let window = FeeOnlyWindow { issued_at: NOW, expires_at: NOW + 60 };

    fee_only_execute(&spec_address(&setup.payer.pubkey()), &system, fee, window, &chain).unwrap()
}

/// The unpaid cancel of `lane`, or of the main nonce.
fn prepare_cancel(setup: &Setup, lane: Option<&Address>, signature: SignatureSlot) -> CancelTransaction {
    CancelTransaction { call: service_call(setup, lane, None, signature), verifier: setup.verifier }
}

fn signed_cancel(setup: &mut Setup, lane: Option<&Address>) -> Vec<Instruction> {
    let cancel = prepare_cancel(setup, lane, SignatureSlot::Inline);
    let signature = setup.owner.sign_message(cancel.text().as_bytes());

    cancel.instructions(signature.as_ref())
}

fn lane_nonce(setup: &Setup, lane: &Address) -> [u8; 32] {
    setup.lane(lane).unwrap().nonce
}

fn sol_text(setup: &mut Setup, lane: Option<&Address>) -> Vec<Instruction> {
    let source = setup.wallet.system_address();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();

    setup.signed_at(&plan, None, lane).unwrap()
}

fn send_expired(setup: &mut Setup, instructions: &[Instruction]) -> Result<TransactionMetadata, Failure> {
    setup.svm.expire_blockhash();

    send(&mut setup.svm, instructions, &[&setup.payer])
}

fn funded_lanes(count: usize) -> (Setup, Vec<Address>) {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let lanes = (0..count).map(|_| initialize_lane(&mut setup, &Keypair::new()).unwrap()).collect();
    let created = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    setup.svm.warp_to_slot(created.saturating_add(1));
    setup.svm.airdrop(&setup.wallet.system_address(), 4 * SOL).unwrap();

    (setup, lanes)
}

#[test]
fn a_cancel_of_the_main_nonce_stops_the_unsent_texts_of_every_lane() {
    let (mut setup, lanes) = funded_lanes(1);
    let lane = lanes.first().unwrap();
    let on_main = sol_text(&mut setup, None);
    let on_lane = sol_text(&mut setup, Some(lane));
    let lane_before = lane_nonce(&setup, lane);

    let cancel = signed_cancel(&mut setup, None);
    send_expired(&mut setup, &cancel).unwrap();
    assert_eq!(lane_nonce(&setup, lane), lane_before);

    for text in [on_main, on_lane] {
        let failed = send_expired(&mut setup, &text).unwrap_err();
        assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    }
    assert_eq!(lamports(&setup.svm, &setup.recipient), SOL);

    let failed = send_expired(&mut setup, &cancel).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::CancelSignature), "{failed}");
}

#[test]
fn a_cancel_of_one_lane_leaves_the_other_lanes_and_the_main_nonce() {
    let (mut setup, lanes) = funded_lanes(2);
    let [cancelled, kept] = <[Address; 2]>::try_from(lanes).unwrap();
    let main_before = main_nonce(&setup.svm, &setup.wallet.address()).unwrap();
    let on_cancelled = sol_text(&mut setup, Some(&cancelled));
    let on_kept = sol_text(&mut setup, Some(&kept));

    let cancel = signed_cancel(&mut setup, Some(&cancelled));
    send_expired(&mut setup, &cancel).unwrap();
    assert_eq!(main_nonce(&setup.svm, &setup.wallet.address()).unwrap(), main_before);

    let failed = send_expired(&mut setup, &on_cancelled).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    send_expired(&mut setup, &on_kept).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
}

#[test]
fn a_cancel_runs_under_a_frozen_empty_scope() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![], 300).unwrap();
    scope.change(&mut setup, ScopeUpdate::SetLock(u8::from(ScopeLock::Frozen)), &scope.admin).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();
    let source = setup.wallet.system_address();
    let refused = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");
    let before = main_nonce(&setup.svm, &setup.wallet.address()).unwrap();

    let cancel = signed_cancel(&mut setup, None);
    send_expired(&mut setup, &cancel).unwrap();
    assert_ne!(main_nonce(&setup.svm, &setup.wallet.address()).unwrap(), before);
}

#[test]
fn a_cancel_runs_while_the_verifier_is_paused() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    setup.svm.airdrop(&setup.wallet.system_address(), 2 * SOL).unwrap();
    let unsent = sol_text(&mut setup, None);
    let accounts = vec![AccountMeta::new(setup.pause, false), AccountMeta::new_readonly(setup.payer.pubkey(), true)];
    let pause = Instruction { program_id: setup.verifier, accounts, data: vec![0x81] };
    send(&mut setup.svm, &[pause], &[&setup.payer]).unwrap();
    let failed = send_expired(&mut setup, &unsent).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::Paused), "{failed}");

    let cancel = signed_cancel(&mut setup, None);
    send_expired(&mut setup, &cancel).unwrap();

    let accounts = vec![AccountMeta::new(setup.pause, false), AccountMeta::new_readonly(setup.payer.pubkey(), true)];
    let resume = Instruction { program_id: setup.verifier, accounts, data: vec![0x82] };
    send(&mut setup.svm, &[resume], &[&setup.payer]).unwrap();
    let failed = send_expired(&mut setup, &unsent).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
}

#[test]
fn a_cancel_refuses_a_passthrough_that_names_the_wallet() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 2 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let intent = setup.prepare(&plan, None).unwrap();
    let cancel = prepare_cancel(&setup, None, SignatureSlot::Inline);
    let signature = setup.owner.sign_message(cancel.text().as_bytes());
    let mut transaction = cancel.call.signed_transaction(signature.as_ref()).unwrap();
    transaction.instructions.extend(intent.inline.transaction.instructions.last().cloned());
    let instructions =
        bound(Transaction { budget: BUDGET, ..transaction }, &setup.verifier, &cancel.call.nonce).unwrap();

    let failed = send_expired(&mut setup, &instructions).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::CancelNotAlone), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

#[test]
fn a_cancel_and_an_intent_refuse_each_other_s_text() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 2 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let intent = setup.prepare(&plan, None).unwrap();
    let cancel = prepare_cancel(&setup, None, SignatureSlot::Inline);
    let intent_signature = setup.owner.sign_message(intent.text.as_bytes());
    let cancel_signature = setup.owner.sign_message(cancel.text().as_bytes());

    let failed = send_expired(&mut setup, &cancel.instructions(intent_signature.as_ref())).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::CancelSignature), "{failed}");
    let failed = send_expired(&mut setup, &intent.instructions(cancel_signature.as_ref(), None).unwrap()).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

/// Only a signature that does not cover the cancel text is `CancelSignature`. An envelope that does
/// not name the owner is a wrong request.
#[test]
fn a_cancel_in_an_envelope_of_another_signer_is_a_wrong_request() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let cancel = prepare_cancel(&setup, None, SignatureSlot::Inline);
    let signature = setup.owner.sign_message(cancel.text().as_bytes());
    let envelope = intents_owner_schemes::offchain::v1_wire(&[[0xff; 32]]);
    let mut transaction = cancel.call.signed_transaction(signature.as_ref()).unwrap();
    let verify = &mut transaction.instructions[0];
    verify.data.splice(2..4, u16::try_from(envelope.len()).unwrap().to_le_bytes());
    verify.data.splice(8..8, envelope);
    let instructions =
        bound(Transaction { budget: BUDGET, ..transaction }, &setup.verifier, &cancel.call.nonce).unwrap();

    let failed = send_expired(&mut setup, &instructions).unwrap_err();
    assert_eq!(failed.error, verify_error(ProgramError::InvalidInstructionData), "{failed}");
}

#[test]
fn an_ml_dsa_44_owner_cancels_with_a_buffered_signature() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    mldsa44::install(&mut setup, 7).unwrap();
    let before = main_nonce(&setup.svm, &setup.wallet.address()).unwrap();
    let writer = spec_address(&setup.payer.pubkey());
    let cancel = prepare_cancel(&setup, None, SignatureSlot::Buffer { writer });
    let text = cancel.text().to_owned();
    mldsa44::buffered_signature(&mut setup, 7, &text).unwrap();

    send_expired(&mut setup, &cancel.instructions(&[])).unwrap();
    assert_ne!(main_nonce(&setup.svm, &setup.wallet.address()).unwrap(), before);
}

/// `call` with the owner's signature of `text`, bound to its compiled message as the service binds
/// it. `edit` changes the transaction before the nonce binds it.
fn relay_bound(
    setup: &Setup,
    call: &VectorTransaction,
    text: &str,
    edit: impl FnOnce(&mut Transaction),
) -> Transaction {
    let signature: [u8; 64] = setup.owner.sign_message(text.as_bytes()).into();
    let mut transaction = call.signed_transaction(&signature).unwrap();
    edit(&mut transaction);
    let decoded = as_relayed(setup, &transaction).unwrap();
    bind_message(&mut transaction, &decoded, &spec_address(&setup.verifier), &call.nonce).unwrap();

    as_relayed(setup, &transaction).unwrap()
}

fn service_cancel(setup: &Setup, lane: Option<&Address>) -> Transaction {
    let call = service_call(setup, lane, None, SignatureSlot::Inline);

    relay_bound(setup, &call, &call.text.signed, |_| {})
}

const RELAY_FEE: u64 = 5_000;

/// The relayed cancel of the main nonce, with `edit` applied, as Kora's gateway reads it.
fn relayed_cancel(setup: &Setup, edit: impl FnOnce(&mut Transaction)) -> Transaction {
    let call = service_call(setup, None, Some(RELAY_FEE), SignatureSlot::Inline);

    relay_bound(setup, &call, &call.text.signed, |transaction| {
        transaction.budget = RELAY_BUDGET;
        edit(transaction);
    })
}

/// The `Passthrough` of a relayed cancel holds one call, `execute`. Its data starts after the
/// `Passthrough` header and the call's account count and data length.
const EXECUTE_DATA: usize = 7;
/// The relay fee of an `execute` with no step: after the discriminator, the step count, the window,
/// the principal's tag and position, and the fee's tag.
const FEE_AMOUNT: core::ops::Range<usize> = EXECUTE_DATA + 31..EXECUTE_DATA + 39;
/// The fee payer of `execute` among the `Passthrough` accounts, after the instructions sysvar, the
/// Vector account and the registry program.
const EXECUTE_FEE_PAYER: usize = 3;

fn fee_passthrough(transaction: &mut Transaction) -> &mut intents_planner::Instruction {
    transaction.instructions.iter_mut().rev().find(|ix| ix.data.starts_with(&[1, 1, 1])).unwrap()
}

fn assert_cancel_refused(setup: &mut Setup, transaction: &Transaction, error: impl Into<anchor_lang::Error>) {
    let system = setup.wallet.system_address();
    let before = lamports(&setup.svm, &system);
    let failed = send_decoded(setup, transaction).unwrap_err();
    // A decoded v1 message holds its budget in the header, so `Verify` is its first instruction.
    assert_eq!(failed.error, format!("InstructionError(0, {:?})", error.into()), "{failed}");
    assert_eq!(lamports(&setup.svm, &system), before);
}

#[test]
fn a_relayed_cancel_pays_its_fee_and_stops_the_unsent_texts() {
    let (mut setup, lanes) = funded_lanes(1);
    let lane = lanes.first().unwrap();
    let on_main = sol_text(&mut setup, None);
    let on_lane = sol_text(&mut setup, Some(lane));
    let system = setup.wallet.system_address();
    let before = lamports(&setup.svm, &system);

    let call = service_call(&setup, None, Some(RELAY_FEE), SignatureSlot::Inline);
    let line = intents_render::relay_line(RELAY_FEE, &spec_address(&setup.payer.pubkey()));
    let text = &call.text.signed;
    assert!(text.starts_with(&format!("cancel every unsent text\n{line}\nNetwork: ")), "{text}");
    let cancel = relayed_cancel(&setup, |_| {});
    let payer = spec_address(&setup.payer.pubkey());
    assert_eq!(vector_fee(&cancel, programs(&setup), &payer), Ok(RELAY_FEE));
    let landed = send_decoded(&mut setup, &cancel).unwrap();
    assert_eq!(lamports(&setup.svm, &system), before - RELAY_FEE);
    println!("relayed cancel: {} CU", landed.compute_units_consumed);

    for text in [on_main, on_lane] {
        let failed = send_expired(&mut setup, &text).unwrap_err();
        assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    }
}

#[test]
fn a_relayed_cancel_of_one_lane_lands() {
    let (mut setup, lanes) = funded_lanes(1);
    let lane = lanes.first().unwrap();
    let on_lane = sol_text(&mut setup, Some(lane));
    let call = service_call(&setup, Some(lane), Some(RELAY_FEE), SignatureSlot::Inline);
    let cancel = relay_bound(&setup, &call, &call.text.signed, |transaction| transaction.budget = RELAY_BUDGET);

    send_decoded(&mut setup, &cancel).unwrap();
    let failed = send_expired(&mut setup, &on_lane).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
}

/// The fee changes the text, so a signature of the unpaid text, or a changed amount, fails.
#[test]
fn a_relayed_cancel_needs_the_relay_line_and_its_amount() {
    let (mut setup, _) = funded_lanes(0);
    let unpaid = service_call(&setup, None, None, SignatureSlot::Inline).text.signed;
    let paid = service_call(&setup, None, Some(RELAY_FEE), SignatureSlot::Inline);
    let without_line = relay_bound(&setup, &paid, &unpaid, |transaction| transaction.budget = RELAY_BUDGET);
    assert_cancel_refused(&mut setup, &without_line, VectorTextError::CancelSignature);

    let changed = relayed_cancel(&setup, |transaction| {
        let data = &mut fee_passthrough(transaction).data;
        assert_eq!(data.get(FEE_AMOUNT), Some(&RELAY_FEE.to_le_bytes()[..]));
        data.splice(FEE_AMOUNT, (RELAY_FEE + 1).to_le_bytes());
    });
    assert_cancel_refused(&mut setup, &changed, VectorTextError::CancelSignature);
}

/// The fee goes only to the fee payer that the text names, and the `Passthrough` holds nothing
/// else.
#[test]
fn a_relayed_cancel_refuses_another_recipient_or_an_extra_call() {
    let (mut setup, _) = funded_lanes(0);
    let other = intents_spec::Address([0x42; 32]);
    let payer = spec_address(&setup.payer.pubkey());
    let elsewhere = relayed_cancel(&setup, |transaction| {
        fee_passthrough(transaction).accounts[EXECUTE_FEE_PAYER] =
            intents_planner::AccountMeta { address: other, role: intents_spec::AccountRole::Writable };
        let verify = transaction.instructions.first_mut().unwrap();
        verify.accounts.iter_mut().filter(|meta| meta.address == payer).for_each(|meta| meta.address = other);
    });
    assert_cancel_refused(&mut setup, &elsewhere, VectorTextError::CancelSignature);

    let system = spec_address(&setup.wallet.system_address());
    let other = payer;
    let extra = relayed_cancel(&setup, |transaction| {
        let passthrough = fee_passthrough(transaction);
        let tail = [&[2][..], &12u16.to_le_bytes(), &[2, 0, 0, 0], &1u64.to_le_bytes()].concat();
        passthrough.data[3] = 2;
        passthrough.data.extend_from_slice(&tail);
        let metas = [intents_spec::Address::default(), system, other].map(|address| intents_planner::AccountMeta {
            address,
            role: intents_spec::AccountRole::new(address != intents_spec::Address::default(), false),
        });
        passthrough.accounts.extend(metas);
    });
    assert_cancel_refused(&mut setup, &extra, RegistryError::WrongInstruction);
}

/// A relayed cancel pays from the system wallet, so it needs a running verifier. The fee is outside
/// the scope's entries, so a frozen own scope and a followed scope pass it, and `execute` counts it
/// as the relay fee.
#[test]
fn a_relayed_cancel_refuses_a_pause_and_counts_its_fee() {
    let (mut setup, _) = funded_lanes(0);
    let accounts = vec![AccountMeta::new(setup.pause, false), AccountMeta::new_readonly(setup.payer.pubkey(), true)];
    let pause = Instruction { program_id: setup.verifier, accounts, data: vec![0x81] };
    send(&mut setup.svm, &[pause], &[&setup.payer]).unwrap();
    let paused = relayed_cancel(&setup, |_| {});
    assert_cancel_refused(&mut setup, &paused, VectorTextError::Paused);

    let (mut setup, _) = funded_lanes(0);
    let scope = setup.scope_address();
    let mut account = setup.svm.get_account(&scope).unwrap();
    account.data[SCOPE_LOCK] = u8::from(ScopeLock::Frozen);
    setup.svm.set_account(scope, account).unwrap();
    let system = setup.wallet.system_address();
    let before = lamports(&setup.svm, &system);
    let frozen = relayed_cancel(&setup, |_| {});
    send_decoded(&mut setup, &frozen).unwrap();
    assert_eq!(before - lamports(&setup.svm, &system), RELAY_FEE);

    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let followed = Scopes::new();
    followed.create(&mut setup, vec![], 300).unwrap();
    install(&mut setup, Keypair::new(), followed.key).unwrap();
    let system = setup.wallet.system_address();
    let before = lamports(&setup.svm, &system);
    let under_followed = relayed_cancel(&setup, |_| {});
    send_decoded(&mut setup, &under_followed).unwrap();
    assert_eq!(before - lamports(&setup.svm, &system), RELAY_FEE);
}

/// The lock follows the eight-byte discriminator and the version byte of a scope.
const SCOPE_LOCK: usize = 9;

#[test]
fn the_service_builder_lands_a_cancel_of_every_lane_and_of_one_lane() {
    let (mut setup, lanes) = funded_lanes(2);
    let [cancelled, kept] = <[Address; 2]>::try_from(lanes).unwrap();
    let on_main = sol_text(&mut setup, None);
    let on_kept = sol_text(&mut setup, Some(&kept));

    let lane_cancel = service_cancel(&setup, Some(&cancelled));
    send_decoded(&mut setup, &lane_cancel).unwrap();
    let on_cancelled = sol_text(&mut setup, Some(&cancelled));
    send_expired(&mut setup, &on_kept).unwrap();

    let main_cancel = service_cancel(&setup, None);
    send_decoded(&mut setup, &main_cancel).unwrap();
    for text in [on_main, on_cancelled] {
        let failed = send_expired(&mut setup, &text).unwrap_err();
        assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    }
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
}
