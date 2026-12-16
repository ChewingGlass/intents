//! Tests of a cancel: a `Verify` of the cancel text and an `Advance` of one nonce, with nothing that
//! runs as the wallet.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_spec::registry::scope::ScopeLock;
use intents_vector_text::{vector_cancel_message, Cluster, VectorTextError};
use registry::instruction as ix;
use registry::RegistryError;

use intents_check_call::relay_payer::{vector_fee, RELAY_BUDGET};
use intents_check_call::vector::{
    bind_message, RelayFee, SignatureSlot, VectorCall, VectorCancel, VectorLane, VectorWallet,
};
use intents_planner::Transaction;

use super::host::{as_relayed, programs, send_decoded};
use super::scope::{install, Scopes};
use super::*;

struct CancelTransaction {
    text: String,
    prepared: Prepared,
    nonce_slot: Address,
}

impl CancelTransaction {
    fn instructions(self, inline_signature: &[u8], buffer: Option<Address>) -> Vec<Instruction> {
        let body = [&0u64.to_le_bytes()[..], &[0, 0], inline_signature].concat();
        let mut instructions = self.prepared.finish(&[body]).unwrap();
        let fixed = [SYSVAR, self.nonce_slot].into_iter().chain(buffer);
        if let Some(verify) = instructions.get_mut(verify_position()) {
            verify.accounts.extend(fixed.map(|key| AccountMeta::new_readonly(key, false)));
        }

        instructions
    }
}

/// The cancel of `lane`, or of the main nonce, with `inner` as a `Passthrough` when it is not empty.
fn prepare_cancel(setup: &mut Setup, lane: Option<&Address>, inner: &[Instruction]) -> CancelTransaction {
    let vector = setup.wallet.address();
    let main = main_nonce(&setup.svm, &vector).unwrap();
    let lane = lane.map(|address| lane_nonce(&setup.svm, address)).transpose().unwrap();
    let effective = lane.as_ref().map_or(main, |lane| solana_sha256_hasher::hashv(&[&lane.nonce, &main]).to_bytes());
    let named = lane.as_ref().map(|lane| spec_address(&lane.address));
    let text = vector_cancel_message(Cluster::Localnet, named.as_ref(), &effective, None);
    let nonce_slot = lane.as_ref().map_or(vector, |lane| lane.address);
    let before = budget_instructions(BUDGET);
    let mut approval = setup.wallet.at(main);
    approval.nonce_account = lane.map(|lane| (lane.address, lane.nonce));
    let options = Options { before: &before, ..Options::default() };
    let prepared = vector_signer::prepare(&[approval], &setup.payer.pubkey(), inner, &options).unwrap();

    CancelTransaction { text, prepared, nonce_slot }
}

fn signed_cancel(setup: &mut Setup, lane: Option<&Address>) -> Vec<Instruction> {
    let cancel = prepare_cancel(setup, lane, &[]);
    let signature = setup.owner.sign_message(cancel.text.as_bytes());

    cancel.instructions(signature.as_ref(), None)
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
    let lane_before = lane_nonce(&setup.svm, lane).unwrap().nonce;

    let cancel = signed_cancel(&mut setup, None);
    send_expired(&mut setup, &cancel).unwrap();
    assert_eq!(lane_nonce(&setup.svm, lane).unwrap().nonce, lane_before);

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
    scope.change(&mut setup, ix::ScopeSetLock { lock: u8::from(ScopeLock::Frozen) }, &scope.admin).unwrap();
    install(&mut setup, Keypair::new(), scope.key).unwrap();
    let unsent = sol_text(&mut setup, None);
    let refused = send_expired(&mut setup, &unsent).unwrap_err();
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
    let inner = setup.checked_span(&plan, false).unwrap().passthrough();
    let cancel = prepare_cancel(&mut setup, None, &inner);
    let signature = setup.owner.sign_message(cancel.text.as_bytes());

    let failed = send_expired(&mut setup, &cancel.instructions(signature.as_ref(), None)).unwrap_err();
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
    let cancel = prepare_cancel(&mut setup, None, &[]);
    let intent_signature = setup.owner.sign_message(intent.text.as_bytes());
    let cancel_signature = setup.owner.sign_message(cancel.text.as_bytes());

    let failed = send_expired(&mut setup, &cancel.instructions(intent_signature.as_ref(), None)).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::CancelSignature), "{failed}");
    let failed = send_expired(&mut setup, &intent.instructions(cancel_signature.as_ref(), None).unwrap()).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

#[test]
fn an_ml_dsa_44_owner_cancels_with_a_buffered_signature() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    mldsa44::install(&mut setup, 7).unwrap();
    let before = main_nonce(&setup.svm, &setup.wallet.address()).unwrap();
    let cancel = prepare_cancel(&mut setup, None, &[]);
    let buffer = mldsa44::buffered_signature(&mut setup, 7, &cancel.text).unwrap();

    send_expired(&mut setup, &cancel.instructions(&[], Some(buffer))).unwrap();
    assert_ne!(main_nonce(&setup.svm, &setup.wallet.address()).unwrap(), before);
}

/// The cancel that the service builds with `VectorCall::cancel`, which pays `relay` to the payer.
fn service_call(setup: &Setup, lane: Option<&Address>, relay: Option<u64>) -> VectorCall {
    let programs = programs(setup);
    let vector = setup.wallet.address();
    let account = setup.svm.get_account(&vector).unwrap();
    let wallet =
        VectorWallet::read(programs, spec_address(&vector), spec_address(&account.owner), &account.data).unwrap();
    let lane = lane.map(|address| {
        let account = setup.svm.get_account(address).unwrap();
        let owner = spec_address(&account.owner);
        VectorLane::read(programs, spec_address(address), owner, &account.data, &spec_address(&vector)).unwrap()
    });
    let cancel = VectorCancel {
        core: programs.core,
        wallet,
        signature: SignatureSlot::Inline,
        cluster: Cluster::Localnet,
        lane,
        fee_payer: spec_address(&setup.payer.pubkey()),
        relay: relay.and_then(NonZeroU64::new),
    };

    VectorCall::cancel(&cancel).unwrap()
}

/// `call` with the owner's signature of `text`, bound to its compiled message. `edit` changes the
/// transaction before the nonce binds it.
fn bound(setup: &Setup, call: &VectorCall, text: &str, edit: impl FnOnce(&mut Transaction)) -> Transaction {
    let signature: [u8; 64] = setup.owner.sign_message(text.as_bytes()).into();
    let mut transaction = call.signed_transaction(&signature).unwrap();
    edit(&mut transaction);
    let decoded = as_relayed(setup, &transaction).unwrap();
    bind_message(&mut transaction, &decoded, &spec_address(&setup.verifier), &call.nonce).unwrap();

    as_relayed(setup, &transaction).unwrap()
}

fn service_cancel(setup: &Setup, lane: Option<&Address>) -> Transaction {
    let call = service_call(setup, lane, None);

    bound(setup, &call, &call.text, |_| {})
}

const RELAY_FEE: u64 = 5_000;

/// The relayed cancel of the main nonce, with `edit` applied, as Kora's gateway reads it.
fn relayed_cancel(setup: &Setup, edit: impl FnOnce(&mut Transaction)) -> Transaction {
    let call = service_call(setup, None, Some(RELAY_FEE));

    bound(setup, &call, &call.text, |transaction| {
        transaction.budget = RELAY_BUDGET;
        edit(transaction);
    })
}

/// The data of the fee's `Passthrough`: its header, the call's account count and data length, the
/// System transfer tag, then the amount.
const FEE_AMOUNT: core::ops::Range<usize> = 11..19;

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

    let call = service_call(&setup, None, Some(RELAY_FEE));
    let fee = RelayFee {
        mint: intents_spec::Address::default(),
        amount: NonZeroU64::new(RELAY_FEE).unwrap(),
        recipient: spec_address(&setup.payer.pubkey()),
    };
    assert!(call.text.starts_with(&format!("cancel every unsent text\n{}\nNetwork: ", fee.line())), "{}", call.text);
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
    let call = service_call(&setup, Some(lane), Some(RELAY_FEE));
    let cancel = bound(&setup, &call, &call.text, |transaction| transaction.budget = RELAY_BUDGET);

    send_decoded(&mut setup, &cancel).unwrap();
    let failed = send_expired(&mut setup, &on_lane).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
}

/// The fee changes the text, so a signature of the unpaid text, or a changed amount, fails.
#[test]
fn a_relayed_cancel_needs_the_relay_line_and_its_amount() {
    let (mut setup, _) = funded_lanes(0);
    let unpaid = service_call(&setup, None, None).text;
    let paid = service_call(&setup, None, Some(RELAY_FEE));
    let without_line = bound(&setup, &paid, &unpaid, |transaction| transaction.budget = RELAY_BUDGET);
    assert_cancel_refused(&mut setup, &without_line, VectorTextError::CancelSignature);

    let changed = relayed_cancel(&setup, |transaction| {
        fee_passthrough(transaction).data.splice(FEE_AMOUNT, (RELAY_FEE + 1).to_le_bytes());
    });
    assert_cancel_refused(&mut setup, &changed, VectorTextError::CancelSignature);
}

/// The fee goes only to a signer of the transaction, and the `Passthrough` holds nothing else.
#[test]
fn a_relayed_cancel_refuses_another_recipient_or_an_extra_call() {
    let (mut setup, _) = funded_lanes(0);
    let other = intents_spec::Address([0x42; 32]);
    let elsewhere = relayed_cancel(&setup, |transaction| {
        fee_passthrough(transaction).accounts.last_mut().unwrap().address = other;
    });
    assert_cancel_refused(&mut setup, &elsewhere, ProgramError::InvalidInstructionData);

    let system = spec_address(&setup.wallet.system_address());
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
    assert_cancel_refused(&mut setup, &extra, VectorTextError::CancelNotAlone);
}

/// A relayed cancel pays from the vault, so it needs a running verifier and an editable own scope
/// without a guard. An unpaid cancel still runs in each case.
#[test]
fn a_relayed_cancel_refuses_a_pause_a_frozen_scope_and_a_shared_scope() {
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
    let frozen = relayed_cancel(&setup, |_| {});
    assert_cancel_refused(&mut setup, &frozen, VectorTextError::CancelRelayScope);
    let unpaid = service_cancel(&setup, None);
    send_decoded(&mut setup, &unpaid).unwrap();

    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let shared = Scopes::new();
    shared.create(&mut setup, vec![], 300).unwrap();
    install(&mut setup, Keypair::new(), shared.key).unwrap();
    setup.svm.airdrop(&setup.wallet.system_address(), SOL).unwrap();
    let under_shared = relayed_cancel(&setup, |_| {});
    assert_cancel_refused(&mut setup, &under_shared, VectorTextError::CancelRelayScope);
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
