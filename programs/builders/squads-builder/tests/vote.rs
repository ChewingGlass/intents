//! A member who changes their vote, against the mainnet Squads v4 program. While a proposal is
//! active, Squads moves a member's approval to a rejection and back. Once it is approved, it takes
//! only cancellations. The builder refuses each approval that Squads would refuse. The definitions of
//! a rejection and a cancellation call Squads with no builder, so Squads makes every check of those.

mod common;

use anchor_v2_testing::{Keypair, Signer};
use intents_planner::Instruction;
use intents_spec::Address;
use intents_squads::{self as squads, VaultTransaction};

use common::{debug, send, solana, spec, squad_of, staged_build, Squad, SOL};

const BUILD_APPROVE: [u8; 8] = [0x54, 0x05, 0xee, 0x4c, 0xfb, 0xa9, 0x4e, 0xeb];
/// `proposal_cancel` with no memo.
const PROPOSAL_CANCEL: [u8; 9] = [0x1b, 0x2a, 0x7f, 0xed, 0x26, 0xa3, 0x54, 0xcb, 0];
const TRANSACTION_INDEX: u64 = 1;
const ACTIVE: u8 = 1;
const APPROVED: u8 = 3;
const CANCELLED: u8 = 6;

/// A proposal's status and the members in each of its vote lists.
#[derive(Debug, PartialEq, Eq)]
struct Votes {
    status: u8,
    approved: Vec<[u8; 32]>,
    rejected: Vec<[u8; 32]>,
    cancelled: Vec<[u8; 32]>,
}

/// The discriminator, the multisig and the index, then the status, its time, and the bump.
const STATUS_OFFSET: usize = 8 + 32 + 8;
const LISTS_OFFSET: usize = STATUS_OFFSET + 1 + 8 + 1;
/// The discriminator, the create key, the config authority, the threshold, the time lock and the
/// transaction index come before the multisig's stale index.
const STALE_INDEX_OFFSET: usize = 8 + 32 + 32 + 2 + 4 + 8;
/// `Permission::Initiate`, which gives no vote.
const INITIATE: u8 = 1;

fn votes(squad: &Squad) -> Result<Votes, String> {
    let proposal = squads::proposal_address(&squad.multisig, TRANSACTION_INDEX)?;
    let data = squad.svm.get_account(&solana(&proposal)).ok_or("no proposal")?.data;
    let status = *data.get(STATUS_OFFSET).ok_or("no status")?;
    let mut rest = data.get(LISTS_OFFSET..).ok_or("no vote lists")?;
    let mut list = || -> Result<Vec<[u8; 32]>, String> {
        let (count, after) = rest.split_first_chunk::<4>().ok_or("no list length")?;
        let len = usize::try_from(u32::from_le_bytes(*count)).map_err(debug)?.checked_mul(32).ok_or("too long")?;
        let (keys, after) = after.split_at_checked(len).ok_or("short list")?;
        rest = after;

        Ok(keys.as_chunks::<32>().0.to_vec())
    };

    Ok(Votes { status, approved: list()?, rejected: list()?, cancelled: list()? })
}

/// A multisig of three members with a threshold of 2, and its first vault transaction by the
/// first member.
fn proposal() -> Result<(Squad, Keypair, Keypair), String> {
    let mut squad = squad_of(3, 2)?;
    let [first, second] = [0, 1].map(|at| squad.members.get(at).map(Keypair::insecure_clone));
    let (first, second) = (first.ok_or("no first member")?, second.ok_or("no second member")?);
    let proposer = spec(&first.pubkey());
    let stored = VaultTransaction {
        multisig: &squad.multisig,
        index: TRANSACTION_INDEX,
        proposer: &proposer,
        instructions: &[],
    };
    send(&mut squad.svm, &first, &stored.create()?, &[&first])?;

    Ok((squad, first, second))
}

/// The builder's instructions for an approval by `member`, or its refusal code.
fn build_approval(squad: &mut Squad, member: &Keypair) -> Result<Vec<Instruction>, String> {
    let data = [&BUILD_APPROVE[..], &TRANSACTION_INDEX.to_le_bytes(), &1u32.to_le_bytes(), &[0]].concat();
    let member = spec(&member.pubkey());
    let accounts = [
        squad.multisig,
        member,
        squads::transaction_address(&squad.multisig, TRANSACTION_INDEX)?,
        squads::proposal_address(&squad.multisig, TRANSACTION_INDEX)?,
    ];

    staged_build(&mut squad.svm, &data, &accounts, &member)
}

fn approve(squad: &mut Squad, member: &Keypair) -> Result<(), String> {
    let instructions = build_approval(squad, member)?;

    send(&mut squad.svm, member, &instructions, &[member])
}

fn reject(squad: &mut Squad, member: &Keypair) -> Result<(), String> {
    let reject = squads::reject(&squad.multisig, TRANSACTION_INDEX, &spec(&member.pubkey()))?;

    send(&mut squad.svm, member, &[reject], &[member])
}

fn cancel(squad: &mut Squad, member: &Keypair) -> Result<(), String> {
    let reject = squads::reject(&squad.multisig, TRANSACTION_INDEX, &spec(&member.pubkey()))?;
    let cancel = Instruction { data: PROPOSAL_CANCEL.to_vec(), ..reject };

    send(&mut squad.svm, member, &[cancel], &[member])
}

/// Changes the data of one of the squad's accounts in place.
fn edit(squad: &mut Squad, address: &Address, change: impl FnOnce(&mut Vec<u8>)) -> Result<(), String> {
    let mut account = squad.svm.get_account(&solana(address)).ok_or("no account")?;
    change(&mut account.data);

    squad.svm.set_account(solana(address), account).map_err(debug)
}

fn assert_refused(sent: Result<(), String>, squads_error: &str) {
    let failed = sent.unwrap_err();
    assert!(failed.contains(squads_error), "{failed}");
}

fn key(member: &Keypair) -> [u8; 32] {
    member.pubkey().to_bytes()
}

#[test]
fn a_member_rejects_what_they_approved_and_approves_what_they_rejected() {
    let (mut squad, member, _) = proposal().unwrap();

    approve(&mut squad, &member).unwrap();
    assert_eq!(build_approval(&mut squad, &member).unwrap_err(), "alreadyVoted");

    reject(&mut squad, &member).unwrap();
    let rejected = Votes { status: ACTIVE, approved: vec![], rejected: vec![key(&member)], cancelled: vec![] };
    assert_eq!(votes(&squad).unwrap(), rejected);
    assert_refused(reject(&mut squad, &member), "AlreadyRejected");
    assert_refused(cancel(&mut squad, &member), "InvalidProposalStatus");

    approve(&mut squad, &member).unwrap();
    let approved = Votes { status: ACTIVE, approved: vec![key(&member)], rejected: vec![], cancelled: vec![] };
    assert_eq!(votes(&squad).unwrap(), approved);
}

#[test]
fn members_cancel_an_approved_proposal_that_no_longer_takes_a_rejection() {
    let (mut squad, first, second) = proposal().unwrap();
    approve(&mut squad, &first).unwrap();
    approve(&mut squad, &second).unwrap();
    assert_eq!(votes(&squad).unwrap().status, APPROVED);
    assert_refused(reject(&mut squad, &first), "InvalidProposalStatus");

    cancel(&mut squad, &first).unwrap();
    let cancelled = votes(&squad).unwrap();
    assert_eq!((cancelled.status, cancelled.cancelled), (APPROVED, vec![key(&first)]));
    assert_refused(cancel(&mut squad, &first), "AlreadyCancelled");

    cancel(&mut squad, &second).unwrap();
    assert_eq!(votes(&squad).unwrap().status, CANCELLED);
}

/// Squads' `proposal_cancel` writes the proposal back without growing it, so it fails when the
/// account has no room for one more key.
#[test]
fn squads_refuses_a_cancellation_that_the_proposal_has_no_room_for() {
    let (mut squad, first, second) = proposal().unwrap();
    approve(&mut squad, &first).unwrap();
    approve(&mut squad, &second).unwrap();

    let proposal = squads::proposal_address(&squad.multisig, TRANSACTION_INDEX).unwrap();
    let used = LISTS_OFFSET + (4 + 2 * 32) + 4 + 4;
    edit(&mut squad, &proposal, |data| data.truncate(used)).unwrap();

    assert_refused(cancel(&mut squad, &first), "AccountDidNotSerialize");
}

#[test]
fn squads_refuses_a_rejection_and_a_cancellation_by_a_key_that_does_not_vote() {
    let (mut squad, first, _) = proposal().unwrap();
    let stranger = Keypair::new();
    squad.svm.airdrop(&stranger.pubkey(), SOL).unwrap();
    assert_refused(reject(&mut squad, &stranger), "NotAMember");
    assert_refused(cancel(&mut squad, &stranger), "NotAMember");

    let multisig = squad.multisig;
    edit(&mut squad, &multisig, |data| {
        let first_key = data.windows(32).rposition(|window| window == key(&first)).unwrap();
        data[first_key + 32] = INITIATE;
    })
    .unwrap();
    assert_refused(reject(&mut squad, &first), "Unauthorized");
    assert_refused(cancel(&mut squad, &first), "Unauthorized");
}

#[test]
fn squads_refuses_a_rejection_of_a_stale_proposal() {
    let (mut squad, member, _) = proposal().unwrap();
    let multisig = squad.multisig;
    let stale = STALE_INDEX_OFFSET..STALE_INDEX_OFFSET + 8;
    edit(&mut squad, &multisig, |data| data[stale].copy_from_slice(&TRANSACTION_INDEX.to_le_bytes())).unwrap();

    assert_refused(reject(&mut squad, &member), "StaleProposal");
}
