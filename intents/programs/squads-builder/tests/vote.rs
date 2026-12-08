//! A member who changes their vote, against the mainnet Squads v4 program. While a proposal is
//! active, Squads moves a member's approval to a rejection and back. Once it is approved, it takes
//! only cancellations. The builder refuses each vote that Squads would refuse.

mod common;

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_squads::{self as squads, VaultTransaction};

use common::{debug, send, solana, spec, squad_of, staged_build, Squad};

const BUILD_APPROVE: [u8; 8] = [0x54, 0x05, 0xee, 0x4c, 0xfb, 0xa9, 0x4e, 0xeb];
const BUILD_REJECT: [u8; 8] = [0xfb, 0xe8, 0xc4, 0x4f, 0xcb, 0x10, 0x84, 0x4b];
const BUILD_CANCEL: [u8; 8] = [0x24, 0x5c, 0x08, 0xd3, 0xea, 0xb0, 0xeb, 0x5b];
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

/// The builder's instructions for the vote of `discriminator` by `member`, or its refusal code.
fn build(
    squad: &mut Squad,
    discriminator: [u8; 8],
    member: &Keypair,
) -> Result<Vec<sdp_intents_planner::Instruction>, String> {
    let data = [&discriminator[..], &TRANSACTION_INDEX.to_le_bytes(), &0u32.to_le_bytes()].concat();
    let member = spec(&member.pubkey());
    let accounts = [
        squad.multisig,
        member,
        squads::transaction_address(&squad.multisig, TRANSACTION_INDEX)?,
        squads::proposal_address(&squad.multisig, TRANSACTION_INDEX)?,
    ];

    staged_build(&mut squad.svm, &data, &accounts, &member)
}

fn vote(squad: &mut Squad, discriminator: [u8; 8], member: &Keypair) -> Result<(), String> {
    let instructions = build(squad, discriminator, member)?;

    send(&mut squad.svm, member, &instructions, &[member])
}

fn key(member: &Keypair) -> [u8; 32] {
    member.pubkey().to_bytes()
}

#[test]
fn a_member_rejects_what_they_approved_and_approves_what_they_rejected() {
    let (mut squad, member, _) = proposal().unwrap();

    vote(&mut squad, BUILD_APPROVE, &member).unwrap();
    assert_eq!(build(&mut squad, BUILD_APPROVE, &member).unwrap_err(), "alreadyVoted");

    vote(&mut squad, BUILD_REJECT, &member).unwrap();
    let rejected = Votes { status: ACTIVE, approved: vec![], rejected: vec![key(&member)], cancelled: vec![] };
    assert_eq!(votes(&squad).unwrap(), rejected);
    assert_eq!(build(&mut squad, BUILD_REJECT, &member).unwrap_err(), "alreadyVoted");
    assert_eq!(build(&mut squad, BUILD_CANCEL, &member).unwrap_err(), "notApproved");

    vote(&mut squad, BUILD_APPROVE, &member).unwrap();
    let approved = Votes { status: ACTIVE, approved: vec![key(&member)], rejected: vec![], cancelled: vec![] };
    assert_eq!(votes(&squad).unwrap(), approved);
}

#[test]
fn members_cancel_an_approved_proposal_that_no_longer_takes_a_rejection() {
    let (mut squad, first, second) = proposal().unwrap();
    vote(&mut squad, BUILD_APPROVE, &first).unwrap();
    vote(&mut squad, BUILD_APPROVE, &second).unwrap();
    assert_eq!(votes(&squad).unwrap().status, APPROVED);
    assert_eq!(build(&mut squad, BUILD_REJECT, &first).unwrap_err(), "notActive");

    vote(&mut squad, BUILD_CANCEL, &first).unwrap();
    let cancelled = votes(&squad).unwrap();
    assert_eq!((cancelled.status, cancelled.cancelled), (APPROVED, vec![key(&first)]));
    assert_eq!(build(&mut squad, BUILD_CANCEL, &first).unwrap_err(), "alreadyVoted");

    vote(&mut squad, BUILD_CANCEL, &second).unwrap();
    assert_eq!(votes(&squad).unwrap().status, CANCELLED);
}

/// Squads' `proposal_cancel` writes the proposal back without growing it, so it fails when the
/// account has no room for one more key. The builder refuses the same cancellation.
#[test]
fn the_builder_refuses_a_cancellation_that_the_proposal_has_no_room_for() {
    let (mut squad, first, second) = proposal().unwrap();
    vote(&mut squad, BUILD_APPROVE, &first).unwrap();
    vote(&mut squad, BUILD_APPROVE, &second).unwrap();
    let cancel = build(&mut squad, BUILD_CANCEL, &first).unwrap();

    let proposal = solana(&squads::proposal_address(&squad.multisig, TRANSACTION_INDEX).unwrap());
    let mut account = squad.svm.get_account(&proposal).unwrap();
    let used = LISTS_OFFSET + (4 + 2 * 32) + 4 + 4;
    account.data.truncate(used);
    squad.svm.set_account(proposal, account).map_err(debug).unwrap();

    let failed = send(&mut squad.svm, &first, &cancel, &[&first]).unwrap_err();
    assert!(failed.contains("AccountDidNotSerialize"), "{failed}");
    assert_eq!(build(&mut squad, BUILD_CANCEL, &first).unwrap_err(), "noRoom");
}
