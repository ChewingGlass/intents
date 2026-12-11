//! An execute whose text and ML-DSA-44 signature do not fit one transaction reads the signature
//! from the relayer's signature buffer, which a transaction before it writes. Only the writer can
//! use its buffer, and only for the bunker that it names. The measuring test prints the size and
//! the compute of both transactions.

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_check_call::bunker::execute_accounts::SIGNATURE_BUFFER;
use sdp_intents_check_call::bunker::{OwnerSignature, RelayFee, SignaturePlacement, SignedTransactions, TextSignature};
use sdp_intents_planner::{AccountMeta, Transaction};
use sdp_intents_spec::AccountRole;
use sdp_intents_squads::VOTE;

use super::kamino::{load_lend, Move, AMOUNT, USDC_LEND};
use super::ml_dsa_44::{key_owner_setup, state, KeyOwner};
use super::*;
use crate::intents::spec_address;
use crate::svm::units_consumed;

const RELAY_FEE: u64 = 10_000;

/// What a sent transaction measured.
struct Measured {
    size: usize,
    units: u64,
    bunker_units: u64,
}

/// Sends `transaction`, which `relayer` pays and signs.
fn send_measured(setup: &mut Setup, relayer: &Keypair, transaction: &Transaction) -> Result<Measured, Failure> {
    let size = sdp_intents_program_testing::v1_size(transaction).map_err(failure)?;
    let fee_payer = spec_address(&relayer.pubkey());
    let sent = send_instructions(&mut setup.svm, &fee_payer, &transaction.instructions, &[relayer]);
    setup.svm.expire_blockhash();
    let sent = sent.map_err(|error| failure(format!("{error:?}")))?;
    let bunker_units = units_consumed(&sent.logs, &bunker::ID).unwrap_or_default();

    Ok(Measured { size, units: sent.compute_units_consumed, bunker_units })
}

fn ml_dsa(signature: &[u8; 2_420]) -> TextSignature<'_> {
    TextSignature::of_text(OwnerSignature::new(bunker::OWNER_ML_DSA_44, signature))
}

fn bunker_of(owner: &sdp_intents_spec::Address) -> Result<sdp_intents_spec::Address, Failure> {
    bunker_addresses(owner).map(|addresses| addresses.bunker())
}

fn buffer_of(bunker: &sdp_intents_spec::Address, writer: &Keypair) -> Result<Address, Failure> {
    bunker_call::signature_buffer_address(bunker, &spec_address(&writer.pubkey()))
        .map(|buffer| solana(&buffer))
        .map_err(failure)
}

fn closed(setup: &Setup, account: &Address) -> bool {
    setup.svm.get_account(account).is_none_or(|account| account.lamports == 0 && account.data.is_empty())
}

/// The write of `signature` by `writer` to its buffer for `bunker`.
fn write(
    writer: &Keypair,
    bunker: &sdp_intents_spec::Address,
    signature: OwnerSignature<'_>,
) -> Result<Instruction, Failure> {
    bunker_call::write_signature_buffer(&spec_address(&writer.pubkey()), bunker, signature).map_err(failure)
}

/// The key owner's vote, and its transactions with the owner's signature in the relayer's buffer.
struct BufferedVote {
    call: BunkerCall,
    transactions: SignedTransactions,
}

fn buffered_vote(setup: &Setup, owner: &KeyOwner, relayer: &Keypair) -> Result<BufferedVote, Failure> {
    let plan = vote_plan(setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey())?;
    let call = BunkerCall::from_plan(&plan, &state(setup, &owner.owner())?).map_err(failure)?;
    let signature = owner.sign(&call.text)?;
    let transactions = bunker_call::buffered_transactions(&call, &ml_dsa(&signature), &spec_address(&relayer.pubkey()))
        .map_err(failure)?;

    Ok(BufferedVote { call, transactions })
}

fn write_transaction(transactions: &SignedTransactions) -> Result<&Transaction, Failure> {
    transactions.signature_buffer.as_ref().ok_or_else(|| failure("the execute reads no buffer".to_owned()))
}

/// A Squads proposal of a Kamino Lend deposit by an ML-DSA-44 owner's vault is over 4,096 bytes
/// with its signature. The relayer writes the signature to its buffer first, and the execute reads
/// it and returns the buffer's rent.
#[test]
#[allow(clippy::print_stdout, reason = "the test reports the measured compute and sizes")]
fn a_large_execute_lands_through_the_signature_buffer() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, ALL_PERMISSIONS).unwrap();
    load_lend(&mut setup, &USDC_LEND).unwrap();
    let deposit = USDC_LEND.stated(Move::Deposit, &setup.vault, AMOUNT);
    let catalog = USDC_LEND.catalog(&setup, Move::Deposit).unwrap();
    let plan = propose(&setup, catalog, &deposit, &relayer.pubkey(), &[], &ProposalOptions::default()).unwrap();
    let call = BunkerCall::from_plan(&plan, &state(&setup, &owner.owner()).unwrap()).unwrap();
    let signature = owner.sign(&call.text).unwrap();
    let fee_payer = spec_address(&relayer.pubkey());

    let inline = bunker_call::signed_transaction(&call, &ml_dsa(&signature), &fee_payer).unwrap();
    let inline_size = sdp_intents_program_testing::v1_size(&inline).unwrap();
    assert!(inline_size > 4_096, "{inline_size} bytes");
    let placement = bunker_call::signature_placement(&call, bunker_call::OwnerKind::MlDsa44, &fee_payer).unwrap();
    assert_eq!(placement, SignaturePlacement::Buffer);
    let unsigned = bunker_call::signed_transaction(&call, &bunker_call::TextSignature::unsigned(), &fee_payer).unwrap();
    let reviewed = bunker_call::unsigned_signature_placement(&unsigned, bunker_call::OwnerKind::MlDsa44).unwrap();
    assert_eq!(reviewed, SignaturePlacement::Buffer);

    let transactions = bunker_call::signed_transactions(&call, &ml_dsa(&signature), &fee_payer).unwrap();
    let buffer = buffer_of(&bunker_of(&owner.owner()).unwrap(), &relayer).unwrap();
    let before = lamports(&setup.svm, &relayer.pubkey());
    let written = send_measured(&mut setup, &relayer, write_transaction(&transactions).unwrap()).unwrap();
    assert!(!closed(&setup, &buffer));
    let executed = send_measured(&mut setup, &relayer, &transactions.execute).unwrap();

    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
    assert!(closed(&setup, &buffer));
    assert_eq!(before - lamports(&setup.svm, &relayer.pubkey()), 2 * 5_000);
    println!(
        "MEASURE ML-DSA-44 Kamino proposal: {inline_size} bytes in one transaction; buffer write {} bytes, {} CU; \
         execute {} bytes, {} CU, {} CU in the bunker",
        written.size, written.units, executed.size, executed.units, executed.bunker_units
    );
}

/// The relayer writes the buffer and takes the relay fee, as Kora's fee payer does on devnet. The
/// execute closes the buffer to the relayer with direct lamport moves. A call into the system
/// program after those moves would see the relayer's credit and not the buffer's debit, and the
/// runtime would refuse the execute as unbalanced.
#[test]
fn a_buffered_execute_pays_its_writer_the_fee_and_the_buffers_rent() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, VOTE).unwrap();
    setup.svm.airdrop(&setup.voter, SOL).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let fee = RelayFee {
        mint: sdp_intents_spec::Address([0; 32]),
        amount: core::num::NonZeroU64::new(RELAY_FEE).unwrap(),
        recipient: spec_address(&relayer.pubkey()),
    };
    let call =
        BunkerCall::from_plan_with_fee(&plan, &state(&setup, &owner.owner()).unwrap(), Some(&fee), None).unwrap();
    let signature = owner.sign(&call.text).unwrap();
    let writer = spec_address(&relayer.pubkey());
    let transactions = bunker_call::buffered_transactions(&call, &ml_dsa(&signature), &writer).unwrap();
    let buffer = buffer_of(&bunker_of(&owner.owner()).unwrap(), &relayer).unwrap();

    send_measured(&mut setup, &relayer, write_transaction(&transactions).unwrap()).unwrap();
    let rent = lamports(&setup.svm, &buffer);
    let before = lamports(&setup.svm, &relayer.pubkey());
    send_measured(&mut setup, &relayer, &transactions.execute).unwrap();

    assert!(closed(&setup, &buffer));
    assert_eq!(lamports(&setup.svm, &relayer.pubkey()), before + rent + RELAY_FEE - 5_000);
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}

/// Another payer's buffer for the bunker, and lamports that it sends to the relayer's buffer, do not
/// stop the relayer's write. The relayer's execute cannot read the other payer's buffer.
#[test]
fn another_payers_buffer_neither_blocks_nor_replaces_the_relayers() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, VOTE).unwrap();
    let other = funded(&mut setup.svm, SOL).unwrap();
    let bunker = bunker_of(&owner.owner()).unwrap();
    let relayer_buffer = buffer_of(&bunker, &relayer).unwrap();
    let prefund = setup.svm.minimum_balance_for_rent_exemption(0);
    setup.svm.airdrop(&relayer_buffer, prefund).unwrap();
    let forged = [7; 2_420];
    let other_write = write(&other, &bunker, OwnerSignature::new(bunker::OWNER_ML_DSA_44, &forged)).unwrap();
    send(&mut setup.svm, &other, &[other_write], &[&other]).unwrap();

    let transactions = buffered_vote(&setup, &owner, &relayer).unwrap().transactions;
    let mut reads_other = transactions.execute.clone();
    let execute = reads_other.instructions.last_mut().unwrap();
    execute.accounts[SIGNATURE_BUFFER] =
        AccountMeta { address: spec_address(&buffer_of(&bunker, &other).unwrap()), role: AccountRole::Writable };
    send_measured(&mut setup, &relayer, write_transaction(&transactions).unwrap()).unwrap();

    let refused = send(&mut setup.svm, &relayer, &reads_other.instructions, &[&relayer]).unwrap_err();
    assert!(refused.is(bunker::BunkerError::WrongSignatureBuffer), "{refused}");
    send_measured(&mut setup, &relayer, &transactions.execute).unwrap();

    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
    assert!(closed(&setup, &relayer_buffer));
    assert!(!closed(&setup, &buffer_of(&bunker, &other).unwrap()));
}

/// A buffer that the relayer wrote for another bunker does not sign this bunker's execute.
#[test]
fn a_buffer_for_another_bunker_is_refused() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, VOTE).unwrap();
    let other_owner = Keypair::new();
    let other = spec_address(&other_owner.pubkey());
    let text = open_text(&other, "mainnet").unwrap();
    let open_signature: [u8; 64] = other_owner.sign_message(text.as_bytes()).into();
    let open = bunker_call::SignedOpen {
        kind: bunker_call::OwnerKind::Ed25519,
        signature: TextSignature::ed25519_text(&open_signature),
    };
    let opening = opening(&spec_address(&relayer.pubkey()), &other, open).unwrap();
    send(&mut setup.svm, &relayer, &opening.instructions, &[&relayer, &opening.create_key]).unwrap();

    let BufferedVote { call, transactions } = buffered_vote(&setup, &owner, &relayer).unwrap();
    let ed25519: [u8; 64] = other_owner.sign_message(call.text.as_bytes()).into();
    let other_bunker = bunker_of(&other).unwrap();
    let other_write = write(&relayer, &other_bunker, OwnerSignature::new(bunker::OWNER_ED25519, &ed25519)).unwrap();
    send(&mut setup.svm, &relayer, &[other_write], &[&relayer]).unwrap();
    let mut reads_other = transactions.execute.clone();
    let execute = reads_other.instructions.last_mut().unwrap();
    execute.accounts[SIGNATURE_BUFFER] = AccountMeta {
        address: spec_address(&buffer_of(&other_bunker, &relayer).unwrap()),
        role: AccountRole::Writable,
    };

    let refused = send(&mut setup.svm, &relayer, &reads_other.instructions, &[&relayer]).unwrap_err();
    assert!(refused.is(bunker::BunkerError::WrongSignatureBuffer), "{refused}");
    assert_ne!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}

/// An execute takes the signature from its args or from the buffer, never from both, and never
/// from a buffer that it does not name.
#[test]
fn a_signature_in_the_args_and_a_buffer_together_are_refused() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, VOTE).unwrap();
    let BufferedVote { call, transactions } = buffered_vote(&setup, &owner, &relayer).unwrap();
    send_measured(&mut setup, &relayer, write_transaction(&transactions).unwrap()).unwrap();
    let buffer = AccountMeta {
        address: transactions.execute.instructions.last().unwrap().accounts[SIGNATURE_BUFFER].address,
        role: AccountRole::Writable,
    };

    let signature = owner.sign(&call.text).unwrap();
    let mut both =
        bunker_call::signed_transaction(&call, &ml_dsa(&signature), &spec_address(&relayer.pubkey())).unwrap();
    both.instructions.last_mut().unwrap().accounts[SIGNATURE_BUFFER] = buffer;
    let refused = send(&mut setup.svm, &relayer, &both.instructions, &[&relayer]).unwrap_err();
    assert!(refused.is(bunker::BunkerError::WrongSignatureBuffer), "{refused}");

    let mut unnamed = transactions.execute.clone();
    unnamed.instructions.last_mut().unwrap().accounts[SIGNATURE_BUFFER] =
        AccountMeta { address: sdp_intents_spec::Address(bunker::ID.to_bytes()), role: AccountRole::Readonly };
    let refused = send(&mut setup.svm, &relayer, &unnamed.instructions, &[&relayer]).unwrap_err();
    assert!(refused.is(bunker::BunkerError::WrongSignatureBuffer), "{refused}");
    assert_ne!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}

/// A second write replaces the signature, and the writer can close a buffer that no execute read.
/// Another account cannot close it.
#[test]
fn the_writer_replaces_or_closes_its_buffer() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, VOTE).unwrap();
    let bunker = bunker_of(&owner.owner()).unwrap();
    let buffer = buffer_of(&bunker, &relayer).unwrap();
    let forged = [7; 2_420];
    let forged_write = write(&relayer, &bunker, OwnerSignature::new(bunker::OWNER_ML_DSA_44, &forged)).unwrap();
    send(&mut setup.svm, &relayer, &[forged_write], &[&relayer]).unwrap();

    let other = funded(&mut setup.svm, SOL).unwrap();
    let mut stolen = bunker_call::close_signature_buffer(&spec_address(&other.pubkey()), &bunker).unwrap();
    stolen.accounts[2].address = spec_address(&buffer);
    assert!(send(&mut setup.svm, &other, &[stolen], &[&other]).is_err());

    let transactions = buffered_vote(&setup, &owner, &relayer).unwrap().transactions;
    send_measured(&mut setup, &relayer, write_transaction(&transactions).unwrap()).unwrap();
    send_measured(&mut setup, &relayer, &transactions.execute).unwrap();
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
    assert!(closed(&setup, &buffer));

    let again = write(&relayer, &bunker, OwnerSignature::new(bunker::OWNER_ML_DSA_44, &forged)).unwrap();
    send(&mut setup.svm, &relayer, &[again], &[&relayer]).unwrap();
    let before = lamports(&setup.svm, &relayer.pubkey());
    let close = bunker_call::close_signature_buffer(&spec_address(&relayer.pubkey()), &bunker).unwrap();
    send(&mut setup.svm, &relayer, &[close], &[&relayer]).unwrap();
    assert!(closed(&setup, &buffer));
    assert!(lamports(&setup.svm, &relayer.pubkey()) > before);
}

/// A buffer takes a signature of either kind, because a new owner that accepts the bunker can have
/// another kind than the owner. The call that reads the buffer checks the kind. A signature of
/// another length than its kind's is refused when it is written.
#[test]
fn a_write_of_another_length_is_refused_and_another_kind_is_kept() {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = key_owner_setup(&owner, VOTE).unwrap();
    let bunker = bunker_of(&owner.owner()).unwrap();

    let short = write(&relayer, &bunker, OwnerSignature::new(bunker::OWNER_ML_DSA_44, &[7; 2_419])).unwrap();
    let refused = send(&mut setup.svm, &relayer, &[short], &[&relayer]).unwrap_err();
    assert!(refused.is(bunker::BunkerError::BadData), "{refused}");

    let ed25519 = write(&relayer, &bunker, OwnerSignature::new(bunker::OWNER_ED25519, &[7; 64])).unwrap();
    send(&mut setup.svm, &relayer, &[ed25519], &[&relayer]).unwrap();
    let buffer = buffer_of(&bunker, &relayer).unwrap();
    let data = setup.svm.get_account(&buffer).unwrap().data;
    let kept = sdp_intents_bunker_text::SignatureBuffer::parse(&data).unwrap();
    assert_eq!(kept.signature.kind(), bunker::OWNER_ED25519);
}

/// An Ed25519 owner's execute reads its signature from the buffer as an ML-DSA-44 owner's does.
#[test]
#[allow(clippy::print_stdout, reason = "the test reports the measured compute and sizes")]
fn an_ed25519_execute_reads_its_signature_from_the_buffer() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let signature: [u8; 64] = owner.sign_message(call.text.as_bytes()).into();
    let signed = TextSignature::ed25519_text(&signature);
    let fee_payer = spec_address(&relayer.pubkey());
    assert!(bunker_call::signed_transactions(&call, &signed, &fee_payer).unwrap().signature_buffer.is_none());

    let transactions = bunker_call::buffered_transactions(&call, &signed, &fee_payer).unwrap();
    let written = send_measured(&mut setup, &relayer, write_transaction(&transactions).unwrap()).unwrap();
    let executed = send_measured(&mut setup, &relayer, &transactions.execute).unwrap();

    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
    assert!(closed(&setup, &buffer_of(&bunker_of(&spec_address(&owner.pubkey())).unwrap(), &relayer).unwrap()));
    println!(
        "MEASURE Ed25519 vote through the buffer: buffer write {} bytes, {} CU; execute {} bytes, {} CU",
        written.size, written.units, executed.size, executed.units
    );
}
