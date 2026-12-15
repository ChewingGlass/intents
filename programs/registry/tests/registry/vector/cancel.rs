//! Tests of a cancel: a `Verify` of the cancel text and an `Advance` of one nonce, with nothing that
//! runs as the wallet.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_spec::scope::ScopeLock;
use intents_vector_text::{vector_cancel_message, Cluster, VectorTextError};
use registry::instruction as ix;
use registry::RegistryError;

use intents_check_call::vector::{bind_message, SignatureSlot, VectorCall, VectorCancel, VectorLane, VectorWallet};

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
    let text = vector_cancel_message(Cluster::Localnet, named.as_ref(), &effective);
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

/// The cancel that the service builds with `VectorCall::cancel`, bound to its compiled message.
fn service_cancel(setup: &Setup, lane: Option<&Address>) -> intents_planner::Transaction {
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
    let payer = spec_address(&setup.payer.pubkey());
    let signature = SignatureSlot::Inline;
    let cancel =
        VectorCancel { core: programs.core, wallet, signature, cluster: Cluster::Localnet, lane, fee_payer: payer };
    let call = VectorCall::cancel(&cancel).unwrap();
    let signature: [u8; 64] = setup.owner.sign_message(call.text.as_bytes()).into();
    let mut transaction = call.signed_transaction(&signature).unwrap();
    let decoded = as_relayed(setup, &transaction).unwrap();
    bind_message(&mut transaction, &decoded, &programs.ed25519, &call.nonce).unwrap();

    as_relayed(setup, &transaction).unwrap()
}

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
