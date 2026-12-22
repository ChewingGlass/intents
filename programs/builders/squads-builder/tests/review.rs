//! A member's review of a proposal, against the mainnet Squads v4 program. `record_review` moves the
//! count only from the last recorded transaction, and only for the member who signs.

mod common;

use anchor_lang::prelude::ProgramError;
use anchor_lang::{Discriminator, InstructionData};
use anchor_v2_testing::{Keypair, Signer};
use intents_builder::BuildError;
use intents_planner::{AccountMeta, Instruction};
use intents_spec::{AccountRole, Address};
use intents_squads::{self as squads, VaultTransaction};
use squads_builder::instruction::{CloseReview, RecordReview};
use squads_builder::review::{ReviewError, ReviewV1, REVIEW_SEED};
use squads_builder::RecordReviewArgs;

use common::{debug, send, solana, spec, squad_of, Squad};

const BUILD_APPROVE: [u8; 8] = [0x54, 0x05, 0xee, 0x4c, 0xfb, 0xa9, 0x4e, 0xeb];
const REVIEWED: u64 = 1;
const OTHER: u64 = 2;

/// Anchor's error when an account is not at the address of its seeds.
const WRONG_SEEDS: &str = "InvalidSeeds";

/// Two active proposals of a multisig with a threshold of 2, and its two members.
struct Fixture {
    squad: Squad,
    member: Keypair,
    other: Keypair,
}

impl Fixture {
    fn new() -> Result<Self, String> {
        let mut squad = squad_of(2, 2)?;
        let [member, other] = [0, 1].map(|at| squad.members.get(at).map(Keypair::insecure_clone));
        let (member, other) = (member.ok_or("no member")?, other.ok_or("no other member")?);
        let proposer = spec(&member.pubkey());

        for index in [REVIEWED, OTHER] {
            let multisig = &squad.multisig;
            let stored = VaultTransaction { multisig, index, proposer: &proposer, instructions: &[] };
            let create = stored.create()?;
            send(&mut squad.svm, &member, &create, &[&member])?;
        }

        Ok(Self { squad, member, other })
    }

    fn proposal(&self, index: u64) -> Result<Address, String> {
        squads::proposal_address(&self.squad.multisig, index)
    }

    fn review(&self, index: u64, member: &Keypair) -> Result<Address, String> {
        let proposal = self.proposal(index)?;
        let seeds = [REVIEW_SEED, &proposal.0, &member.pubkey().to_bytes()];

        Ok(spec(&solana_address::Address::find_program_address(&seeds, &squads_builder::ID).0))
    }

    /// The count of `member` for the proposal at `index`, if the review exists.
    fn count(&self, index: u64, member: &Keypair) -> Result<Option<u32>, String> {
        let account = self.squad.svm.get_account(&solana(&self.review(index, member)?));
        let Some(account) = account.filter(|account| !account.data.is_empty()) else { return Ok(None) };
        let count = account.data.strip_prefix(ReviewV1::DISCRIMINATOR).ok_or("not a review")?;

        Ok(Some(u32::from_le_bytes(count.try_into().map_err(debug)?)))
    }

    fn record(&self, index: u64, member: &Keypair, first: u32, last: u32) -> Result<Instruction, String> {
        let signer = spec(&member.pubkey());

        Ok(Instruction {
            program: spec(&squads_builder::ID),
            accounts: metas([
                (signer, AccountRole::WritableSigner),
                (signer, AccountRole::ReadonlySigner),
                (self.proposal(index)?, AccountRole::Readonly),
                (self.review(index, member)?, AccountRole::Writable),
                (Address::default(), AccountRole::Readonly),
            ]),
            data: RecordReview { args: RecordReviewArgs { first, last } }.data(),
        })
    }

    fn close(&self, index: u64, member: &Keypair, recipient: &Address) -> Result<Instruction, String> {
        Ok(Instruction {
            program: spec(&squads_builder::ID),
            accounts: metas([
                (*recipient, AccountRole::Writable),
                (spec(&member.pubkey()), AccountRole::ReadonlySigner),
                (self.proposal(index)?, AccountRole::Readonly),
                (self.review(index, member)?, AccountRole::Writable),
            ]),
            data: CloseReview {}.data(),
        })
    }

    fn send(&mut self, signer: &Keypair, instructions: &[Instruction]) -> Result<(), String> {
        send(&mut self.squad.svm, signer, instructions, &[signer])
    }

    /// Records `parts` of the proposal at [`REVIEWED`] in one transaction of the member.
    fn record_parts(&mut self, parts: &[(u32, u32)]) -> Result<(), String> {
        let member = self.member.insecure_clone();
        let records: Vec<Instruction> = parts
            .iter()
            .map(|(first, last)| self.record(REVIEWED, &member, *first, *last))
            .collect::<Result<_, _>>()?;

        self.send(&member, &records)
    }

    fn reviewed(&self) -> Result<Option<u32>, String> {
        self.count(REVIEWED, &self.member)
    }
}

fn metas<const N: usize>(accounts: [(Address, AccountRole); N]) -> Vec<AccountMeta> {
    accounts.map(|(address, role)| AccountMeta { address, role }).to_vec()
}

fn code(error: ReviewError) -> String {
    debug(anchor_lang::Error::from(error))
}

/// The definitions name the two discriminators as funder slots and in `squads.v4.closeReview`, and
/// `squads.v4.batch` derives the review from the seed.
#[test]
fn the_review_seed_and_discriminators_are_pinned() {
    assert_eq!(REVIEW_SEED, b"review");
    assert_eq!(ReviewV1::DISCRIMINATOR, [0x44, 0x1f, 0xb6, 0xa8, 0x18, 0x1b, 0xd1, 0x6b]);
    assert_eq!(RecordReview::DISCRIMINATOR, [0x01, 0x8d, 0x17, 0xd9, 0xe3, 0x98, 0x22, 0xe2]);
    assert_eq!(CloseReview::DISCRIMINATOR, [0x28, 0x44, 0xa7, 0x32, 0xdf, 0xb6, 0xbb, 0x42]);
}

#[test]
fn a_review_grows_only_from_the_last_recorded_transaction() {
    let mut fixture = Fixture::new().unwrap();
    let out_of_order = code(ReviewError::OutOfOrder);

    let skipped = fixture.record_parts(&[(2, 2)]).unwrap_err();
    assert!(skipped.contains(&out_of_order), "{skipped}");
    assert_eq!(fixture.reviewed().unwrap(), None);
    fixture.record_parts(&[(1, 2)]).unwrap();
    assert_eq!(fixture.reviewed().unwrap(), Some(2));

    for (first, last) in [(1, 2), (2, 3), (4, 4), (0, 4)] {
        let refused = fixture.record_parts(&[(first, last)]).unwrap_err();
        assert!(refused.contains(&out_of_order), "{first} to {last}: {refused}");
        assert_eq!(fixture.reviewed().unwrap(), Some(2));
    }

    fixture.record_parts(&[(3, 5)]).unwrap();
    assert_eq!(fixture.reviewed().unwrap(), Some(5));
}

#[test]
fn two_parts_in_one_transaction_record_in_order_or_not_at_all() {
    let mut fixture = Fixture::new().unwrap();

    for parts in [[(3, 4), (1, 2)], [(1, 2), (1, 2)], [(1, 2), (2, 4)]] {
        let refused = fixture.record_parts(&parts).unwrap_err();
        assert!(refused.contains(&code(ReviewError::OutOfOrder)), "{parts:?}: {refused}");
        assert_eq!(fixture.reviewed().unwrap(), None);
    }

    fixture.record_parts(&[(1, 2), (3, 4)]).unwrap();
    assert_eq!(fixture.reviewed().unwrap(), Some(4));
}

/// The other member has no count of their own, and no instruction of theirs takes the member's.
#[test]
fn a_member_neither_uses_nor_changes_the_review_of_another() {
    let mut fixture = Fixture::new().unwrap();
    fixture.record_parts(&[(1, 2)]).unwrap();
    let other = fixture.other.insecure_clone();
    let theirs = fixture.review(REVIEWED, &fixture.member).unwrap();

    let own = fixture.record(REVIEWED, &other, 3, 4).unwrap();
    let refused = fixture.send(&other, &[own]).unwrap_err();
    assert!(refused.contains(&code(ReviewError::OutOfOrder)), "{refused}");

    let mut record = fixture.record(REVIEWED, &other, 3, 4).unwrap();
    record.accounts[3].address = theirs;
    let mut close = fixture.close(REVIEWED, &other, &spec(&other.pubkey())).unwrap();
    close.accounts[3].address = theirs;

    for borrowed in [record, close] {
        let refused = fixture.send(&other, &[borrowed]).unwrap_err();
        assert!(refused.contains(WRONG_SEEDS), "{refused}");
    }

    assert_eq!(fixture.reviewed().unwrap(), Some(2));
}

/// The member does not sign, and the other member pays.
#[test]
fn a_review_changes_only_with_the_signature_of_its_member() {
    let mut fixture = Fixture::new().unwrap();
    fixture.record_parts(&[(1, 2)]).unwrap();
    let (member, other) = (fixture.member.insecure_clone(), fixture.other.insecure_clone());
    let payer = spec(&other.pubkey());

    let mut record = fixture.record(REVIEWED, &member, 3, 4).unwrap();
    record.accounts[0].address = payer;
    record.accounts[1].role = AccountRole::Readonly;
    let mut close = fixture.close(REVIEWED, &member, &payer).unwrap();
    close.accounts[1].role = AccountRole::Readonly;

    for unsigned in [record, close] {
        let refused = fixture.send(&other, &[unsigned]).unwrap_err();
        assert!(refused.contains("MissingRequiredSignature"), "{refused}");
    }

    assert_eq!(fixture.reviewed().unwrap(), Some(2));
}

#[test]
fn a_review_of_one_proposal_does_not_count_for_another() {
    let mut fixture = Fixture::new().unwrap();
    fixture.record_parts(&[(1, 2)]).unwrap();
    let member = fixture.member.insecure_clone();

    let own = fixture.record(OTHER, &member, 3, 4).unwrap();
    let refused = fixture.send(&member, &[own]).unwrap_err();
    assert!(refused.contains(&code(ReviewError::OutOfOrder)), "{refused}");

    let mut borrowed = fixture.record(OTHER, &member, 3, 4).unwrap();
    borrowed.accounts[3].address = fixture.review(REVIEWED, &member).unwrap();
    let refused = fixture.send(&member, &[borrowed]).unwrap_err();
    assert!(refused.contains(WRONG_SEEDS), "{refused}");
    assert_eq!(fixture.count(OTHER, &member).unwrap(), None);
}

#[test]
fn a_review_grows_only_while_the_proposal_takes_votes() {
    let mut fixture = Fixture::new().unwrap();
    fixture.record_parts(&[(1, 2)]).unwrap();
    let (member, multisig) = (fixture.member.insecure_clone(), fixture.squad.multisig);
    let reject = squads::reject(&multisig, REVIEWED, &spec(&member.pubkey())).unwrap();
    fixture.send(&member, &[reject]).unwrap();

    let refused = fixture.record_parts(&[(3, 4)]).unwrap_err();
    assert!(refused.contains(&code(ReviewError::NotActive)), "{refused}");
    assert_eq!(fixture.reviewed().unwrap(), Some(2));
}

/// A closed review starts again from the first transaction, so a close cannot skip one.
#[test]
fn a_close_returns_the_rent_and_a_new_review_starts_from_the_first_transaction() {
    let mut fixture = Fixture::new().unwrap();
    fixture.record_parts(&[(1, 2)]).unwrap();
    let member = fixture.member.insecure_clone();
    let review = solana(&fixture.review(REVIEWED, &member).unwrap());
    let rent = fixture.squad.svm.get_account(&review).unwrap().lamports;
    let recipient = Address(Keypair::new().pubkey().to_bytes());

    let close = fixture.close(REVIEWED, &member, &recipient).unwrap();
    let skip = fixture.record(REVIEWED, &member, 3, 4).unwrap();
    let refused = fixture.send(&member, &[close.clone(), skip.clone()]).unwrap_err();
    assert!(refused.contains(&code(ReviewError::OutOfOrder)), "{refused}");

    fixture.send(&member, &[close]).unwrap();
    assert_eq!(fixture.squad.svm.get_account(&solana(&recipient)).unwrap().lamports, rent);
    assert_eq!(fixture.reviewed().unwrap(), None);

    let refused = fixture.send(&member, &[skip]).unwrap_err();
    assert!(refused.contains(&code(ReviewError::OutOfOrder)), "{refused}");
    fixture.record_parts(&[(1, 1)]).unwrap();
    assert_eq!(fixture.reviewed().unwrap(), Some(1));
}

/// Anyone can send lamports to the address of a review before it exists.
#[test]
fn a_funded_address_starts_with_a_count_of_zero() {
    let mut fixture = Fixture::new().unwrap();
    let review = solana(&fixture.review(REVIEWED, &fixture.member).unwrap());
    fixture.squad.svm.airdrop(&review, common::SOL).map_err(debug).unwrap();

    let skipped = fixture.record_parts(&[(2, 2)]).unwrap_err();
    assert!(skipped.contains(&code(ReviewError::OutOfOrder)), "{skipped}");
    fixture.record_parts(&[(1, 2)]).unwrap();
    assert_eq!(fixture.reviewed().unwrap(), Some(2));
}

/// A build writes its result into the last account of its call, which anyone can make the review of
/// another member. The review is shorter than each result, so the write fails.
#[test]
fn a_build_cannot_write_its_result_into_a_review() {
    let mut fixture = Fixture::new().unwrap();
    fixture.record_parts(&[(1, 2)]).unwrap();
    let attacker = fixture.other.insecure_clone();
    let multisig = fixture.squad.multisig;
    let accounts = [
        multisig,
        spec(&attacker.pubkey()),
        squads::transaction_address(&multisig, OTHER).unwrap(),
        fixture.proposal(OTHER).unwrap(),
    ];
    let named = accounts.iter().chain(&accounts).map(|address| (*address, AccountRole::Readonly));
    let review = (fixture.review(REVIEWED, &fixture.member).unwrap(), AccountRole::Writable);
    let accounts: Vec<AccountMeta> =
        named.chain([review]).map(|(address, role)| AccountMeta { address, role }).collect();
    let too_large = debug(ProgramError::from(BuildError::TooLarge));

    // The builder refuses the vote at the wrong index, and it writes the refusal too.
    for index in [OTHER, REVIEWED] {
        let build = Instruction {
            program: spec(&squads_builder::ID),
            accounts: accounts.clone(),
            data: [&BUILD_APPROVE[..], &index.to_le_bytes(), &1u32.to_le_bytes(), &[0]].concat(),
        };
        let refused = fixture.send(&attacker, &[build]).unwrap_err();
        assert!(refused.contains(&too_large), "{refused}");
        assert_eq!(fixture.reviewed().unwrap(), Some(2));
    }
}
