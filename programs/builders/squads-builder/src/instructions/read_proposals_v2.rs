//! `read_proposals_v2`: the open proposals among a multisig's last `PROPOSAL_WINDOW` transactions,
//! with their votes and whether each time lock has passed, for the `multisig.proposals` read
//! interface. It builds no instructions. Round 1 reads the multisig and asks for the proposal and
//! the transaction at each index of the window, and round 2 reads them.
//!
//! A proposal is open when it is active or approved and no later config change made it stale. Squads
//! still executes an approved vault transaction or batch that went stale, so that one is open too.
//!
//! The read hides nothing that Squads holds in the window. A proposal or a transaction that it cannot
//! read has a row that says so. The first output is the first index of the window.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::{self, Loaded};
use intents_builder::address::{from_spec, to_spec};
use intents_builder::Build;
use intents_engine::find_program_address;
use pinocchio::account::AccountView;

use crate::batch::Batch;
use crate::config::ConfigTransaction;
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{
    Proposal, Settings, StoredTransaction, VaultTransaction, ACTIVE, APPROVED, CANCELLED, SEED_PREFIX,
    SEED_TRANSACTION, SQUADS,
};

/// The most recent transactions that the read looks at.
pub const PROPOSAL_WINDOW: u64 = 20;
const SEED_PROPOSAL: &[u8] = b"proposal";
/// The words of a config change that `ConfigTransaction` cannot read, such as a spending limit.
const UNREAD_CHANGE: &str =
    "a change of the multisig that this list cannot read; it can change members, the threshold or spending limits";
const BATCH: &str = "a batch, whose transactions this list does not show";
const UNREAD_TRANSACTION: &str = "a transaction of a kind that this list cannot read";

#[derive(Accounts)]
pub struct ReadProposalsV2 {
    pub multisig: Loaded<Settings<'static>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadProposalsV2Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadProposalsV2>, args: ReadProposalsV2Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let clock = Clock::get()?;

    finish(read_proposals(&mut build, &ctx.accounts.multisig, &clock), build)
}

/// An open proposal, as the outputs list it.
struct Open {
    index: u64,
    status: &'static str,
    approved: Vec<[u8; 32]>,
    rejected: Vec<[u8; 32]>,
    cancelled: Vec<[u8; 32]>,
    approved_at: Option<i64>,
    transaction: Address,
    change: String,
}

impl Open {
    /// The proposal is approved and past the multisig's time lock.
    fn is_executable(&self, settings: &Settings<'_>, clock: &Clock) -> bool {
        self.approved_at.is_some_and(|approved_at| {
            clock.unix_timestamp.saturating_sub(approved_at) >= i64::from(settings.time_lock)
        })
    }
}

fn read_proposals(
    build: &mut Build<'_>,
    multisig: &Loaded<Settings<'_>>,
    clock: &Clock,
) -> core::result::Result<(), Stop> {
    let data = multisig.data()?;
    let settings = Settings::read(&data)?;
    let first = settings.transaction_index.saturating_sub(PROPOSAL_WINDOW).saturating_add(1);

    let indexes: Vec<u64> = (first..=settings.transaction_index).collect();
    let addresses = indexes
        .iter()
        .map(|index| proposal_accounts(multisig.address(), *index))
        .collect::<core::result::Result<Vec<_>, Refusal>>()?
        .concat();

    let accounts = build.require_accounts(&addresses)?;

    let stale_index = settings.stale_transaction_index;
    let open = indexes
        .iter()
        .zip(accounts.as_chunks::<2>().0)
        .filter_map(|(index, [proposal, transaction])| open_proposal(*index, proposal, transaction, stale_index))
        .collect::<Vec<_>>();

    let approvals = Votes::of(&open, |proposal| &proposal.approved)?;
    let rejections = Votes::of(&open, |proposal| &proposal.rejected)?;
    let cancellations = Votes::of(&open, |proposal| &proposal.cancelled)?;

    let outputs = ProposalsOutputs {
        first_index: first,
        indexes: open.iter().map(|proposal| proposal.index).collect(),
        statuses: open.iter().map(|proposal| proposal.status).collect(),
        approval_counts: approvals.counts,
        approvers: approvals.voters,
        transactions: open.iter().map(|proposal| proposal.transaction).collect(),
        changes: open.iter().map(|proposal| proposal.change.as_str()).collect(),
        rejection_counts: rejections.counts,
        rejecters: rejections.voters,
        cancellation_counts: cancellations.counts,
        cancellers: cancellations.voters,
        executable: open.iter().map(|proposal| proposal.is_executable(&settings, clock)).collect(),
    };

    Ok(build.outputs(&outputs)?)
}

/// The outputs of `multisig.proposals`.
#[derive(AnchorSerialize)]
struct ProposalsOutputs<'a> {
    first_index: u64,
    indexes: Vec<u64>,
    statuses: Vec<&'static str>,
    approval_counts: Vec<u16>,
    approvers: Vec<&'a [u8; 32]>,
    transactions: Vec<Address>,
    changes: Vec<&'a str>,
    rejection_counts: Vec<u16>,
    rejecters: Vec<&'a [u8; 32]>,
    cancellation_counts: Vec<u16>,
    cancellers: Vec<&'a [u8; 32]>,
    executable: Vec<bool>,
}

/// One kind of vote: each proposal's count of voters, then the voters of every proposal in order.
struct Votes<'a> {
    counts: Vec<u16>,
    voters: Vec<&'a [u8; 32]>,
}

impl<'a> Votes<'a> {
    fn of(open: &'a [Open], voters: fn(&Open) -> &[[u8; 32]]) -> core::result::Result<Self, Refusal> {
        let counts = open
            .iter()
            .map(|proposal| u16::try_from(voters(proposal).len()).map_err(|_| Refusal::BadAccount))
            .collect::<core::result::Result<_, _>>()?;

        Ok(Self { counts, voters: open.iter().flat_map(voters).collect() })
    }
}

/// The proposal and the transaction at `index`, in that order.
fn proposal_accounts(multisig: &Address, index: u64) -> core::result::Result<[Address; 2], Refusal> {
    let index = index.to_le_bytes();
    let transaction: [&[u8]; 4] = [SEED_PREFIX, multisig.as_ref(), SEED_TRANSACTION, &index];
    let proposal: [&[u8]; 5] = [SEED_PREFIX, multisig.as_ref(), SEED_TRANSACTION, &index, SEED_PROPOSAL];
    let derive =
        |seeds: &[&[u8]]| find_program_address(seeds, &to_spec(&SQUADS)).map(from_spec).ok_or(Refusal::BadAccount);

    Ok([derive(&proposal)?, derive(&transaction)?])
}

/// The proposal at `index` when it is open, or when the read cannot tell. An index whose proposal
/// Squads does not hold, such as an executed transaction that was closed, has none.
fn open_proposal(index: u64, proposal: &AccountView, transaction: &AccountView, stale_index: u64) -> Option<Open> {
    account::data::<StoredTransaction>(proposal)?;

    let data = account::data::<Proposal>(proposal);
    let read = data.as_ref().and_then(|data| Proposal::read(data).ok()).filter(|read| read.status <= CANCELLED);
    let config = account::data::<ConfigTransaction>(transaction).is_some();
    let status = match read.as_ref().map(|read| read.status) {
        None => "unknown",
        Some(ACTIVE) if index > stale_index => "active",
        Some(APPROVED) if index > stale_index || !config => "approved",
        Some(_) => return None,
    };

    Some(Open {
        index,
        status,
        approved: read.as_ref().map_or_else(Vec::new, |read| read.approved.to_vec()),
        rejected: read.as_ref().map_or_else(Vec::new, |read| read.rejected.to_vec()),
        cancelled: read.as_ref().map_or_else(Vec::new, |read| read.cancelled.to_vec()),
        approved_at: read.as_ref().filter(|read| read.status == APPROVED).and_then(|read| read.status_since),
        transaction: *transaction.address(),
        change: change_words(transaction),
    })
}

/// What `transaction` does, in words. A vault transaction has none, because its stored intent names it.
fn change_words(transaction: &AccountView) -> String {
    if account::data::<VaultTransaction>(transaction).is_some() {
        return String::new();
    }

    if account::data::<Batch>(transaction).is_some() {
        return BATCH.into();
    }

    account::data::<ConfigTransaction>(transaction).map_or_else(
        || UNREAD_TRANSACTION.into(),
        |config| ConfigTransaction::read(&config).map_or_else(|_| UNREAD_CHANGE.into(), |stored| stored.change),
    )
}
