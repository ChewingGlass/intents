//! Tests of the Vector ML-DSA-44 verifier `text-mldsa44`: the key expansion, the verification and
//! the signature buffer.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the helpers panic like the tests that call them"
)]

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::{Address, ErrorCode};
use anchor_v2_testing::litesvm::types::TransactionMetadata;
use anchor_v2_testing::{Keypair, Signer};
use fips204::ml_dsa_44::{self, PrivateKey};
use fips204::traits::{KeyGen, SerDes, Signer as MlSigner};
use intents_owner_schemes::{MlDsa44, StoredKeyScheme};
use intents_planner::Plan;
use intents_program_testing::definitions;
use intents_spec::registry::vector_identity::VectorScope;
use intents_vector_text::VectorTextError;
use pinocchio::error::ProgramError;
use vector_signer::{VectorAccount, VectorSigner};

use super::{
    buffer_instruction, identity, open_buffer, verify_error, verify_position, write_signature, Setup, TextTransaction,
    MLDSA44_VERIFIER,
};
use crate::svm::{lamports, send, Failure, SOL};

const SIGNATURE_LEN: usize = 2_420;
/// The bytes that one `Expand` call appends to the identity.
const STEP: usize = 1_024;
/// The bytes before the prepared key in the added part of the identity.
const PADDING: usize = 1;
const SIGNING_SEED: [u8; 32] = [8; 32];

fn key(seed: u8) -> (Vec<u8>, PrivateKey) {
    let (public, private) = ml_dsa_44::KG::keygen_from_seed(&[seed; 32]);

    (public.into_bytes().to_vec(), private)
}

fn sign(private: &PrivateKey, text: &str) -> Vec<u8> {
    private.try_sign_with_seed(&SIGNING_SEED, text.as_bytes(), &[]).unwrap().to_vec()
}

/// The signature of `text` by the ML-DSA-44 key of `seed`.
pub(crate) fn signature(seed: u8, text: &str) -> Vec<u8> {
    sign(&key(seed).1, text)
}

/// The address of the wallet that the ML-DSA-44 key of `seed` owns, which signs for the wallet.
pub(crate) fn voter(seed: u8) -> Address {
    let identity = identity(&key(seed).0, VectorScope::Own, 0);

    VectorSigner::new(MLDSA44_VERIFIER, &identity, |_| Ok(Vec::new())).system_address()
}

/// Makes the wallet of `setup` belong to the ML-DSA-44 key of `seed`, with a signature buffer.
pub(crate) fn install(setup: &mut Setup, seed: u8) -> Result<(), Failure> {
    setup.initialize_mldsa44(&key(seed).0)?;
    open_buffer(setup)?;

    Ok(())
}

/// The instructions of `statement`, with the buffer holding the signature of `text` by the key of `seed`.
pub(crate) fn instructions(
    setup: &mut Setup,
    statement: TextTransaction,
    seed: u8,
    text: &str,
) -> Result<Vec<Instruction>, Failure> {
    let buffer = buffered_signature(setup, seed, text)?;

    statement.instructions(&[], Some(buffer))
}

/// Writes the signature of `text` by the key of `seed` into the payer's buffer, and answers the buffer.
pub(crate) fn buffered_signature(setup: &mut Setup, seed: u8, text: &str) -> Result<Address, Failure> {
    let writer = setup.payer.pubkey();
    let buffer = Address::find_program_address(&[b"signature", writer.as_ref()], &setup.verifier).0;
    write_signature(setup, buffer, &sign(&key(seed).1, text))?;

    Ok(buffer)
}

struct Ready {
    setup: Setup,
    owner: PrivateKey,
    public: Vec<u8>,
    plan: Plan,
    source: Address,
    buffer: Address,
}

impl Ready {
    fn new() -> Self {
        let (public, owner) = key(7);
        let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
        setup.initialize_mldsa44(&public).unwrap();
        let source = setup.wallet.system_address();
        setup.svm.airdrop(&source, 3 * SOL).unwrap();
        let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
        let buffer = open_buffer(&mut setup).unwrap();

        Self { setup, owner, public, plan, source, buffer }
    }

    fn statement(&mut self) -> TextTransaction {
        self.setup.prepare(&self.plan, None).unwrap()
    }

    /// The instructions of the statement, with the buffer holding `signature`.
    fn transaction(&mut self, statement: TextTransaction, signature: &[u8]) -> Vec<Instruction> {
        write_signature(&mut self.setup, self.buffer, signature).unwrap();

        statement.instructions(&[], Some(self.buffer)).unwrap()
    }

    fn signed(&mut self, sign_with: impl FnOnce(&PrivateKey, &str) -> Vec<u8>) -> Vec<Instruction> {
        let statement = self.statement();
        let signature = sign_with(&self.owner, &statement.text);

        self.transaction(statement, &signature)
    }

    fn send(&mut self, instructions: &[Instruction]) -> Result<TransactionMetadata, Failure> {
        self.setup.svm.expire_blockhash();

        send(&mut self.setup.svm, instructions, &[&self.setup.payer])
    }

    fn assert_refused(&mut self, instructions: &[Instruction], error: impl Into<anchor_lang::Error>) {
        let failed = self.send(instructions).unwrap_err();
        assert_eq!(failed.error, verify_error(error), "{failed}");
        assert_eq!(lamports(&self.setup.svm, &self.source), 3 * SOL);
    }

    fn assert_lands(&mut self, instructions: &[Instruction]) {
        self.send(instructions).unwrap();
        assert_eq!(lamports(&self.setup.svm, &self.source), 2 * SOL);
    }

    fn vector_data(&self) -> Vec<u8> {
        self.setup.svm.get_account(&self.setup.wallet.address()).unwrap().data
    }

    fn set_vector_data(&mut self, data: Vec<u8>) {
        let address = self.setup.wallet.address();
        let mut account = self.setup.svm.get_account(&address).unwrap();
        account.data = data;
        self.setup.svm.set_account(address, account).unwrap();
    }

    /// The length of the vector account before the added part of the identity.
    fn base_len(&self) -> usize {
        VectorAccount::HEADER_LEN + identity(&self.public, VectorScope::Own, 0).len()
    }

    fn expand(&mut self) -> Result<TransactionMetadata, Failure> {
        let accounts = vec![AccountMeta::new_readonly(self.setup.wallet.address(), false)];
        let expand = Instruction { program_id: self.setup.verifier, accounts, data: Vec::new() };

        self.send(&[expand])
    }

    fn expand_with(&mut self, data: Vec<u8>) -> Result<TransactionMetadata, Failure> {
        self.set_vector_data(data);

        self.expand()
    }
}

fn buffer_call(ready: &mut Ready, fee_payer: &Keypair, writer: &Address, data: Vec<u8>) -> Result<(), Failure> {
    let seeds: &[&[u8]] = &[b"signature", writer.as_ref()];
    let buffer = Address::find_program_address(seeds, &ready.setup.verifier).0;
    let accounts = vec![AccountMeta::new(*writer, fee_payer.pubkey() == *writer), AccountMeta::new(buffer, false)];
    let call = Instruction { program_id: ready.setup.verifier, accounts, data };
    ready.setup.svm.expire_blockhash();

    send(&mut ready.setup.svm, &[call], &[fee_payer]).map(drop)
}

fn funded_stranger(ready: &mut Ready) -> Keypair {
    let stranger = Keypair::new();
    ready.setup.svm.airdrop(&stranger.pubkey(), SOL).unwrap();

    stranger
}

/// The key of the wallet signer in `packages/owner-keys`, which its fixture pins.
fn wallet_signer_key() -> Vec<u8> {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../packages/owner-keys/src/signers/fixtures/ml-dsa-44-signatures.json"
    ))
    .unwrap();
    let hex = fixture["publicKey"].as_str().unwrap().as_bytes();

    hex.chunks(2).map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap()).collect()
}

/// `text-mldsa44` tests that the host form verifies the signatures of the wallet signer.
#[test]
fn vector_expands_the_key_of_the_wallet_signer_to_the_form_that_the_host_prepares() {
    let key = wallet_signer_key();
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    setup.initialize_mldsa44(&key).unwrap();
    let data = setup.svm.get_account(&setup.wallet.address()).unwrap().data;
    let prepared_start = VectorAccount::HEADER_LEN + identity(&key, VectorScope::Own, 0).len() + PADDING;
    let mut host = vec![0; MlDsa44::PREPARED_LEN];
    MlDsa44::prepare(&key, &mut host, 0).unwrap();

    assert_eq!(data[prepared_start..], host[..]);
}

#[test]
fn a_buffered_signature_of_the_owner_lands_and_cannot_replay() {
    let mut ready = Ready::new();
    let transaction = ready.signed(sign);
    ready.assert_lands(&transaction);

    let failed = ready.send(&transaction).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_eq!(lamports(&ready.setup.svm, &ready.source), 2 * SOL);
}

#[test]
fn a_signature_of_another_key_fails() {
    let mut ready = Ready::new();
    let (_, stranger) = key(9);
    let transaction = ready.signed(|_, text| sign(&stranger, text));
    ready.assert_refused(&transaction, VectorTextError::WrongSignature);

    let transaction = ready.signed(sign);
    ready.assert_lands(&transaction);
}

#[test]
fn a_signature_of_another_text_or_a_corrupt_signature_fails() {
    let mut ready = Ready::new();
    let other_text = ready.signed(|owner, text| sign(owner, &format!("{text}.")));
    ready.assert_refused(&other_text, VectorTextError::WrongSignature);

    let flipped = ready.signed(|owner, text| {
        let mut signature = sign(owner, text);
        signature[100] ^= 1;

        signature
    });
    ready.assert_refused(&flipped, VectorTextError::WrongSignature);

    let zeros = ready.signed(|_, _| vec![0; SIGNATURE_LEN]);
    ready.assert_refused(&zeros, VectorTextError::WrongSignature);

    let unwritten = ready.statement().instructions(&[], Some(ready.buffer)).unwrap();
    ready.assert_refused(&unwritten, VectorTextError::WrongSignature);
}

#[test]
fn a_signature_buffer_that_the_verifier_does_not_own_fails() {
    let mut ready = Ready::new();
    let transaction = ready.signed(sign);
    let mut account = ready.setup.svm.get_account(&ready.buffer).unwrap();
    account.owner = Address::default();
    ready.setup.svm.set_account(ready.buffer, account).unwrap();
    // The account is no buffer, so the verifier reads the signature inline, and the data holds none.
    ready.assert_refused(&transaction, ProgramError::InvalidInstructionData);
}

impl Ready {
    /// The statement with `sign_with`'s signature inline in `Verify`, and no buffer.
    fn inline(&mut self, sign_with: impl FnOnce(&PrivateKey, &str) -> Vec<u8>) -> Vec<Instruction> {
        let statement = self.statement();
        let signature = sign_with(&self.owner, &statement.text);

        statement.instructions(&signature, None).unwrap()
    }
}

#[test]
fn an_inline_signature_lands_without_a_buffer_and_cannot_replay() {
    let mut ready = Ready::new();
    let transaction = ready.inline(sign);
    ready.assert_lands(&transaction);
    assert_eq!(lamports(&ready.setup.svm, &ready.source), 2 * SOL);

    let failed = ready.send(&transaction).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
}

/// An inline signature of another key, of another text, or a corrupt one fails, as a buffered one does.
#[test]
fn an_inline_signature_of_another_key_or_text_fails() {
    let mut ready = Ready::new();
    let (_, stranger) = key(9);
    let other_key = ready.inline(|_, text| sign(&stranger, text));
    ready.assert_refused(&other_key, VectorTextError::WrongSignature);

    let other_text = ready.inline(|owner, text| sign(owner, &format!("{text} ")));
    ready.assert_refused(&other_text, VectorTextError::WrongSignature);

    let zeros = ready.inline(|_, _| vec![0; SIGNATURE_LEN]);
    ready.assert_refused(&zeros, VectorTextError::WrongSignature);
}

/// With the buffer named, the inline bytes join the invocation, which then fails to decode.
#[test]
fn a_buffer_and_an_inline_signature_together_fail() {
    let mut ready = Ready::new();
    let statement = ready.statement();
    let signature = sign(&ready.owner, &statement.text);
    write_signature(&mut ready.setup, ready.buffer, &signature).unwrap();
    let with_both = statement.instructions(&signature, Some(ready.buffer)).unwrap();
    ready.assert_refused(&with_both, ProgramError::InvalidInstructionData);
}

/// The relay transaction that the service builds for an ML-DSA-44 owner: the signature inline, Kora
/// as the fee payer, and the vault paying the relay fee.
#[test]
fn a_relayed_inline_signature_lands_within_the_relay_bounds() {
    use intents_check_call::relay_payer::{vector_fee, RELAY_COMPUTE_UNIT_LIMIT};
    use intents_message::{MessageVersion, WireMessage};

    let mut ready = Ready::new();
    let fee = core::num::NonZeroU64::new(1_000);
    let system = ready.setup.wallet.system_address();
    let plan = ready.setup.paid_plan("system.token.transfer", system, Address::default(), SOL, fee).unwrap();
    let call = super::host::relay_call(&ready.setup, &plan).unwrap();
    let signature = sign(&ready.owner, &call.text.signed);
    let relayed = super::host::signed_relay(&ready.setup, &call, &signature, 0, |_| {}).unwrap();
    let programs = super::host::programs(&ready.setup);
    let payer = crate::intents::spec_address(&ready.setup.payer.pubkey());
    assert_eq!(vector_fee(&relayed, programs, &payer), Ok(1_000));

    let message = WireMessage::compile(&relayed, ready.setup.svm.latest_blockhash(), MessageVersion::V1, &[]).unwrap();
    message.check_size().unwrap();
    let landed = super::host::send_decoded(&mut ready.setup, &relayed).unwrap();
    assert!(landed.compute_units_consumed < u64::from(RELAY_COMPUTE_UNIT_LIMIT));
    assert_eq!(lamports(&ready.setup.svm, &ready.source), 2 * SOL - 1_000);
    println!("relayed ML-DSA-44 send: {} CU, {} bytes", landed.compute_units_consumed, message.signed_len());
}

#[test]
fn a_partly_expanded_key_fails_to_verify() {
    let mut ready = Ready::new();
    let transaction = ready.signed(sign);
    let full = ready.vector_data();
    let base = ready.base_len();

    for len in [base, base + PADDING, base + PADDING + STEP, base + PADDING + 2 * STEP, full.len() - 1] {
        ready.set_vector_data(full[..len].to_vec());
        ready.assert_refused(&transaction, ProgramError::InvalidAccountData);
    }

    ready.set_vector_data(full);
    ready.assert_lands(&transaction);
}

#[test]
fn an_expand_answers_at_each_whole_step_and_on_a_complete_key() {
    let mut ready = Ready::new();
    let full = ready.vector_data();
    let base = ready.base_len();

    for len in [base, base + PADDING, base + PADDING + STEP, full.len()] {
        ready.expand_with(full[..len].to_vec()).unwrap_or_else(|failed| panic!("{len}: {failed}"));
    }
}

#[test]
fn an_expand_of_another_length_fails() {
    let mut ready = Ready::new();
    let full = ready.vector_data();
    let base = ready.base_len();
    let extended = [full.clone(), vec![0]].concat();
    let cases = [
        full[..base + PADDING + 1].to_vec(),
        full[..base + PADDING + 2].to_vec(),
        full[..base + PADDING + STEP + 1].to_vec(),
        full[..full.len() - 1].to_vec(),
        extended,
    ];

    for data in cases {
        let len = data.len();
        let failed = ready.expand_with(data).unwrap_err();
        assert!(failed.error.contains("InvalidAccountData"), "{len}: {failed}");
    }
}

#[test]
fn an_expand_with_the_padding_changed_or_on_another_account_fails() {
    let mut ready = Ready::new();
    let mut data = ready.vector_data();
    let base = ready.base_len();
    data[base + PADDING - 1] = 1;
    let failed = ready.expand_with(data[..base + PADDING + STEP].to_vec()).unwrap_err();
    assert!(failed.error.contains("InvalidAccountData"), "{failed}");

    let accounts = vec![AccountMeta::new_readonly(ready.setup.payer.pubkey(), false)];
    let expand = Instruction { program_id: ready.setup.verifier, accounts, data: Vec::new() };
    assert!(ready.send(&[expand]).is_err());
}

/// The entrypoint takes an instruction without data as `Expand` only with exactly one account.
#[test]
fn an_expand_with_another_account_count_fails() {
    let mut ready = Ready::new();
    let vector = AccountMeta::new_readonly(ready.setup.wallet.address(), false);
    let payer = AccountMeta::new_readonly(ready.setup.payer.pubkey(), false);

    for accounts in [vec![], vec![vector.clone(), payer]] {
        let count = accounts.len();
        let expand = Instruction { program_id: ready.setup.verifier, accounts, data: Vec::new() };
        let failed = ready.send(&[expand]).unwrap_err();
        assert!(failed.error.contains("InvalidInstructionData"), "{count}: {failed}");
    }

    ready.expand().unwrap();
}

/// The envelope length in the head of `Verify`, and where the envelope starts, after the head.
const ENVELOPE_LENGTH: core::ops::Range<usize> = 2..4;
const ENVELOPE_START: usize = 8;

/// The verifier refuses any envelope, a well-formed off-chain message header among them.
#[test]
fn an_envelope_fails() {
    let well_formed = intents_owner_schemes::offchain::v1_wire(&[[1; 32]]);

    for envelope in [vec![1u8, 2, 3], well_formed] {
        let mut ready = Ready::new();
        let mut transaction = ready.signed(sign);
        let verify = &mut transaction[verify_position()];
        assert_eq!(verify.data.get(ENVELOPE_LENGTH), Some(&[0, 0][..]));
        let length = u16::try_from(envelope.len()).unwrap().to_le_bytes();
        verify.data.splice(ENVELOPE_LENGTH, length);
        verify.data.splice(ENVELOPE_START..ENVELOPE_START, envelope);
        ready.assert_refused(&transaction, ProgramError::InvalidInstructionData);
    }
}

#[test]
fn another_writer_cannot_write_to_or_close_the_buffer() {
    let mut ready = Ready::new();
    let stranger = funded_stranger(&mut ready);
    let owner_writer = ready.setup.payer.pubkey();
    let before = ready.setup.svm.get_account(&ready.buffer).unwrap();
    let write = [&[0x86][..], &0u16.to_le_bytes(), &3u32.to_le_bytes(), &[1, 2, 3]].concat();

    buffer_call(&mut ready, &stranger, &stranger.pubkey(), write.clone()).unwrap_err();
    buffer_call(&mut ready, &stranger, &stranger.pubkey(), vec![0x87]).unwrap_err();

    for data in [write.clone(), vec![0x87]] {
        let accounts = vec![AccountMeta::new(stranger.pubkey(), true), AccountMeta::new(ready.buffer, false)];
        let call = Instruction { program_id: ready.setup.verifier, accounts, data };
        let failed = send(&mut ready.setup.svm, &[call], &[&stranger]).unwrap_err();
        let refusal = anchor_lang::Error::from(ErrorCode::ConstraintSeeds);
        assert_eq!(failed.error, format!("InstructionError(0, {refusal:?})"), "{failed}");
    }

    let unsigned = ready.setup.svm.get_account(&ready.buffer).unwrap();
    assert_eq!(unsigned, before);

    let accounts = vec![AccountMeta::new(owner_writer, false), AccountMeta::new(ready.buffer, false)];
    let call = Instruction { program_id: ready.setup.verifier, accounts, data: write };
    ready.setup.svm.expire_blockhash();
    send(&mut ready.setup.svm, &[call], &[&stranger]).unwrap_err();
    assert_eq!(ready.setup.svm.get_account(&ready.buffer).unwrap(), before);
}

#[test]
fn a_writer_opens_one_buffer_and_another_writer_opens_its_own() {
    let mut ready = Ready::new();
    open_buffer(&mut ready.setup).unwrap_err();

    let stranger = funded_stranger(&mut ready);
    let stranger_address = stranger.pubkey();
    let seeds: &[&[u8]] = &[b"signature", stranger_address.as_ref()];
    let own = Address::find_program_address(seeds, &ready.setup.verifier).0;
    let accounts = vec![
        AccountMeta::new(stranger.pubkey(), true),
        AccountMeta::new(own, false),
        AccountMeta::new_readonly(Address::default(), false),
    ];
    let init = Instruction { program_id: ready.setup.verifier, accounts, data: vec![0x85] };
    send(&mut ready.setup.svm, &[init], &[&stranger]).unwrap();

    assert_ne!(own, ready.buffer);
    assert_eq!(ready.setup.svm.get_account(&own).unwrap().data.len(), SIGNATURE_LEN);
}

#[test]
fn a_write_out_of_range_fails_and_a_write_to_the_end_lands() {
    let mut ready = Ready::new();
    let payer = ready.setup.payer.insecure_clone();
    let writer = payer.pubkey();
    let write = |start: u16, len: usize| {
        [&[0x86][..], &start.to_le_bytes(), &u32::try_from(len).unwrap().to_le_bytes(), &vec![9; len]].concat()
    };
    let before = ready.setup.svm.get_account(&ready.buffer).unwrap();

    for (start, len) in [(2_400, 21), (2_420, 1), (u16::MAX, 1), (0, SIGNATURE_LEN + 1)] {
        buffer_call(&mut ready, &payer, &writer, write(start, len)).unwrap_err();
    }

    assert_eq!(ready.setup.svm.get_account(&ready.buffer).unwrap(), before);

    buffer_call(&mut ready, &payer, &writer, write(2_419, 1)).unwrap();
    buffer_call(&mut ready, &payer, &writer, write(2_420, 0)).unwrap();
    assert_eq!(ready.setup.svm.get_account(&ready.buffer).unwrap().data.last(), Some(&9));
}

#[test]
fn the_writer_closes_its_buffer_for_its_rent_and_a_closed_buffer_verifies_nothing() {
    let mut ready = Ready::new();
    let transaction = ready.signed(sign);
    let rent = lamports(&ready.setup.svm, &ready.buffer);
    let before = lamports(&ready.setup.svm, &ready.setup.payer.pubkey());

    let close = buffer_instruction(&ready.setup, ready.buffer, vec![0x87]);
    ready.send(&[close]).unwrap();
    assert_eq!(lamports(&ready.setup.svm, &ready.buffer), 0);
    assert!(lamports(&ready.setup.svm, &ready.setup.payer.pubkey()) > before + rent - 100_000);
    ready.assert_refused(&transaction, ProgramError::InvalidInstructionData);

    open_buffer(&mut ready.setup).unwrap();
    let transaction = ready.signed(sign);
    ready.assert_lands(&transaction);
}
