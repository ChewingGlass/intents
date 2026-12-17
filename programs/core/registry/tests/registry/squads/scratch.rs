//! The registry reads the intent's part of the text from the scratch account that its own
//! `begin_inner_intent` created. The begin call refuses an account that a begin call of its slot
//! wrote, and accepts only the fee payer's PDA or a new account that signs. So no account that another
//! instruction wrote stands in for the text that the registry renders.

use anchor_lang::solana_program::instruction::Instruction;
use anchor_v2_testing::{Keypair, Signer};
use intents_spec::registry::scratch::{IntentScratchHeaderV1, INTENT_SCRATCH_DISCRIMINATOR};
use intents_squads::{INITIATE, VOTE};
use registry::RegistryError;
use solana_account::Account;

use super::*;
use crate::intents::spec_address;

struct SignedVote {
    member: Member,
    instructions: Vec<Instruction>,
    scratch: Address,
}

/// The Vector account's approval of the stored transaction, signed by its owner, with the scratch
/// account of its fee payer.
fn signed_vote() -> Result<SignedVote, Failure> {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE | VOTE)?;
    member.propose(NEXT_INDEX)?;
    let plan = member.vote_plan(Vote::Approve, NEXT_INDEX)?;
    let instructions = member.signed(&plan)?;
    let scratch = registry::state::scratch::scratch_address(&member.payer().pubkey())?.0;

    Ok(SignedVote { member, instructions, scratch })
}

/// A scratch account of `payer` that the registry owns and that holds `text`, which a begin call of
/// `slot` wrote.
fn written_elsewhere(payer: &Address, slot: u64, text: &[u8]) -> Result<Account, Failure> {
    let payer = spec_address(payer);
    let header = IntentScratchHeaderV1::new(payer, slot, 0, text.len()).ok_or_else(|| failure("too long".into()))?;
    let data = [&INTENT_SCRATCH_DISCRIMINATOR[..], bytemuck::bytes_of(&header), text].concat();

    Ok(Account { lamports: SOL, data, owner: registry::ID, ..Account::default() })
}

/// `instructions` with `to` in place of the account `from`, in each instruction.
fn naming(instructions: &[Instruction], from: &Address, to: &Address, signer: bool) -> Vec<Instruction> {
    let mut changed = instructions.to_vec();
    changed.iter_mut().flat_map(|instruction| &mut instruction.accounts).filter(|meta| meta.pubkey == *from).for_each(
        |meta| {
            meta.pubkey = *to;
            meta.is_signer = signer;
        },
    );

    changed
}

/// A scratch account of the same slot at the fee payer's PDA is refused, and the registry reads no
/// text.
#[test]
fn a_begin_call_refuses_a_scratch_account_of_its_own_slot() {
    let SignedVote { mut member, instructions, scratch } = signed_vote().unwrap();
    let slot = member.squads.svm.get_sysvar::<solana_clock::Clock>().slot;
    let existing = written_elsewhere(&member.payer().pubkey(), slot, b"chewing.glass/multisig.approve").unwrap();
    member.squads.svm.set_account(scratch, existing.clone()).unwrap();

    let failed = member.send(&instructions).unwrap_err();
    assert!(failed.is(RegistryError::ScratchExists), "{failed}");
    assert_eq!(member.squads.svm.get_account(&scratch).map(|account| account.data), Some(existing.data));
    assert_ne!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));

    member.squads.svm.set_account(scratch, Account::default()).unwrap();
    member.send(&instructions).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
    assert!(member.squads.svm.get_account(&scratch).is_none_or(|account| account.lamports == 0));
}

/// A scratch account that an earlier slot left at the fee payer's PDA does not stop the vote. The
/// begin call closes it to the fee payer, then writes the text that the registry reads.
#[test]
fn a_stale_scratch_account_does_not_stop_the_vote() {
    let SignedVote { mut member, instructions, scratch } = signed_vote().unwrap();
    let payer = member.payer().pubkey();
    let slot = member.squads.svm.get_sysvar::<solana_clock::Clock>().slot;
    let stale = written_elsewhere(&payer, slot, b"chewing.glass/multisig.reject").unwrap();
    member.squads.svm.set_account(scratch, stale).unwrap();
    member.squads.svm.warp_to_slot(slot + 1);
    let before = member.squads.svm.get_balance(&payer).unwrap_or_default();

    let sent = member.send(&instructions).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
    assert_eq!(member.squads.svm.get_balance(&payer).unwrap_or_default(), before + SOL - sent.fee);
    assert!(member.squads.svm.get_account(&scratch).is_none_or(|account| account.lamports == 0));
}

/// The registry reads the account at the scratch place of its own begin call. Another payer's PDA
/// there is refused, so a scratch account that an earlier instruction left with a text never
/// reaches the registry's reading.
#[test]
fn the_registry_reads_no_scratch_account_that_its_begin_call_did_not_create() {
    let SignedVote { mut member, instructions, scratch } = signed_vote().unwrap();
    let other = Keypair::new();
    let elsewhere = registry::state::scratch::scratch_address(&other.pubkey()).unwrap().0;
    let text = written_elsewhere(&other.pubkey(), 0, b"chewing.glass/multisig.approve").unwrap();
    member.squads.svm.set_account(elsewhere, text).unwrap();

    let failed = member.send(&naming(&instructions, &scratch, &elsewhere, false)).unwrap_err();
    assert!(failed.is(RegistryError::WrongAccount), "{failed}");

    let signer = Keypair::new();
    member.squads.svm.airdrop(&signer.pubkey(), SOL).unwrap();
    let payer = member.payer();
    let signed = naming(&instructions, &scratch, &signer.pubkey(), true);
    let failed = crate::svm::send(&mut member.squads.svm, &signed, &[&payer, &signer]).unwrap_err();
    assert!(failed.is(RegistryError::ScratchNotNew), "{failed}");
    assert_ne!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}
