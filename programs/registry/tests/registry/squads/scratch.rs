//! A bunker reads the intent's part of the text from the scratch account that its own
//! `begin_inner_intent` created. The begin call refuses an account that a begin call of its slot
//! wrote, and accepts only the fee payer's PDA or a new account that signs. So no account that another instruction wrote
//! stands in for the text that the registry renders.

use anchor_v2_testing::{Keypair, Signer};
use registry::RegistryError;
use sdp_intents_planner::AccountMeta;
use sdp_intents_spec::scratch::{IntentScratchHeaderV1, INTENT_SCRATCH_DISCRIMINATOR};
use sdp_intents_spec::AccountRole;
use sdp_intents_squads::VOTE;
use solana_account::Account;

use super::*;
use crate::intents::spec_address;

/// The bunker's fixed accounts, then the check's fee payer, rent payer, two indexes and two versions
/// come before the scratch account.
const SCRATCH: usize = sdp_intents_check_call::bunker::execute_accounts::UNPAID_CHECK + 6;

struct SignedVote {
    setup: Setup,
    relayer: Keypair,
    execute: Instruction,
}

/// The bunker's approval of the stored transaction, signed by its owner, as the bunker runs it.
fn signed_vote() -> Result<SignedVote, Failure> {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE)?;
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey())?;
    let call = bunker_call(&mut setup, &plan, &owner)?;
    let signature: [u8; 64] = owner.sign_message(call.text.as_bytes()).into();
    let signed = bunker_call::TextSignature::ed25519_text(&signature);
    let transaction =
        bunker_call::signed_transaction(&call, &signed, &spec_address(&relayer.pubkey())).map_err(failure)?;
    let execute = transaction.instructions.last().cloned().ok_or_else(|| failure("no execute".into()))?;

    Ok(SignedVote { setup, relayer, execute })
}

/// A scratch account of `payer` that the registry owns and that holds `text`, which a begin call of
/// `slot` wrote.
fn written_elsewhere(payer: &Address, slot: u64, text: &[u8]) -> Result<Account, Failure> {
    let payer = spec_address(payer);
    let header = IntentScratchHeaderV1::new(payer, slot, 0, text.len()).ok_or_else(|| failure("too long".into()))?;
    let data = [&INTENT_SCRATCH_DISCRIMINATOR[..], bytemuck::bytes_of(&header), text].concat();

    Ok(Account { lamports: SOL, data, owner: registry::ID, ..Account::default() })
}

fn scratch_of(execute: &Instruction) -> Result<Address, Failure> {
    let meta = execute.accounts.get(SCRATCH).ok_or_else(|| failure("no scratch account".into()))?;

    Ok(solana(&meta.address))
}

/// A scratch account of the same slot at the relay's PDA is refused, and the bunker reads no text.
#[test]
fn a_begin_call_refuses_a_scratch_account_of_its_own_slot() {
    let SignedVote { mut setup, relayer, execute } = signed_vote().unwrap();
    let scratch = scratch_of(&execute).unwrap();
    let slot = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    let existing = written_elsewhere(&relayer.pubkey(), slot, b"chewing.glass/multisig.approve").unwrap();
    setup.svm.set_account(scratch, existing.clone()).unwrap();

    let failed = send(&mut setup.svm, &relayer, std::slice::from_ref(&execute), &[&relayer]).unwrap_err();
    assert!(failed.is(RegistryError::ScratchExists), "{failed}");
    assert_eq!(setup.svm.get_account(&scratch).map(|account| account.data), Some(existing.data));
    assert_ne!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));

    setup.svm.set_account(scratch, Account::default()).unwrap();
    send(&mut setup.svm, &relayer, &[execute], &[&relayer]).unwrap();
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
    assert!(setup.svm.get_account(&scratch).is_none_or(|account| account.lamports == 0));
}

/// A scratch account that an earlier slot left at the relayer's PDA does not stop the bunker. The
/// begin call closes it to the relayer, then writes the text that the bunker reads.
#[test]
fn a_stale_scratch_account_does_not_stop_the_bunker() {
    let SignedVote { mut setup, relayer, execute } = signed_vote().unwrap();
    let scratch = scratch_of(&execute).unwrap();
    let slot = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    let stale = written_elsewhere(&relayer.pubkey(), slot, b"chewing.glass/multisig.reject").unwrap();
    setup.svm.set_account(scratch, stale).unwrap();
    setup.svm.warp_to_slot(slot + 1);
    let before = setup.svm.get_balance(&relayer.pubkey()).unwrap_or_default();

    let fee_payer = spec_address(&relayer.pubkey());
    let sent = sdp_intents_program_testing::send_instructions(&mut setup.svm, &fee_payer, &[execute], &[&relayer])
        .map_err(|error| format!("{error:?}"))
        .unwrap();
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
    assert_eq!(setup.svm.get_balance(&relayer.pubkey()).unwrap_or_default(), before + SOL - sent.fee);
    assert!(setup.svm.get_account(&scratch).is_none_or(|account| account.lamports == 0));
}

/// The bunker reads the account at the scratch place of its own begin call. Another payer's PDA
/// there is refused, so a scratch account that an earlier instruction left with a text never
/// reaches the bunker.
#[test]
fn a_bunker_reads_no_scratch_account_that_its_begin_call_did_not_create() {
    let SignedVote { mut setup, relayer, mut execute } = signed_vote().unwrap();
    let other = Keypair::new();
    let elsewhere = registry::state::scratch::scratch_address(&other.pubkey()).0;
    let text = written_elsewhere(&other.pubkey(), 0, b"chewing.glass/multisig.approve").unwrap();
    setup.svm.set_account(elsewhere, text).unwrap();

    execute.accounts[SCRATCH].address = spec_address(&elsewhere);
    let failed = send(&mut setup.svm, &relayer, &[execute.clone()], &[&relayer]).unwrap_err();
    assert!(failed.is(RegistryError::WrongAccount), "{failed}");

    let signer = Keypair::new();
    setup.svm.airdrop(&signer.pubkey(), SOL).unwrap();
    execute.accounts[SCRATCH] =
        AccountMeta { address: spec_address(&signer.pubkey()), role: AccountRole::WritableSigner };
    let failed = send(&mut setup.svm, &relayer, &[execute], &[&relayer, &signer]).unwrap_err();
    assert!(failed.is(RegistryError::ScratchNotNew), "{failed}");
    assert_ne!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}
