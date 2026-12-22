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
use intents_builder::Build;
use intents_engine::find_program_address;
use intents_spec::Address as SpecAddress;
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
    approved_at: Option<i64>,
    transaction: Address,
    change: String,
}

fn read_proposals(
    build: &mut Build<'_>,
    multisig: &Loaded<Settings<'_>>,
    clock: &Clock,
) -> core::result::Result<(), Stop> {
    let data = multisig.data()?;
    let settings = Settings::read(&data)?;
    let first = settings.transaction_index.saturating_sub(PROPOSAL_WINDOW).saturating_add(1);
    build.output(&first.to_le_bytes());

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

    write_outputs(build, &open)?;

    write_vote_outputs(build, &open, &settings, clock)
}

/// The proposal and the transaction at `index`, in that order.
fn proposal_accounts(multisig: &Address, index: u64) -> core::result::Result<[Address; 2], Refusal> {
    let index = index.to_le_bytes();
    let transaction: [&[u8]; 4] = [SEED_PREFIX, multisig.as_ref(), SEED_TRANSACTION, &index];
    let proposal: [&[u8]; 5] = [SEED_PREFIX, multisig.as_ref(), SEED_TRANSACTION, &index, SEED_PROPOSAL];
    let squads = SpecAddress(SQUADS.to_bytes());
    let derive = |seeds: &[&[u8]]| {
        find_program_address(seeds, &squads).map(|found| Address::new_from_array(found.0)).ok_or(Refusal::BadAccount)
    };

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

/// The outputs after the first index, in the interface's order: the indexes, the statuses, each
/// proposal's count of approvals, the approvers of every proposal in order, the transactions, and
/// the changes.
fn write_outputs(build: &mut Build<'_>, open: &[Open]) -> core::result::Result<(), Stop> {
    build.output_count(open.len())?;
    open.iter().for_each(|proposal| build.output(&proposal.index.to_le_bytes()));

    build.output_count(open.len())?;
    open.iter().try_for_each(|proposal| build.output_bytes(proposal.status.as_bytes()))?;

    build.output_count(open.len())?;
    for proposal in open {
        let count = u16::try_from(proposal.approved.len()).map_err(|_| Refusal::BadAccount)?;
        build.output(&count.to_le_bytes());
    }

    build.output_count(open.iter().map(|proposal| proposal.approved.len()).sum())?;
    open.iter().flat_map(|proposal| &proposal.approved).for_each(|approver| build.output(approver));

    build.output_count(open.len())?;
    open.iter().for_each(|proposal| build.output(proposal.transaction.as_ref()));

    build.output_count(open.len())?;
    open.iter().try_for_each(|proposal| build.output_bytes(proposal.change.as_bytes()))?;

    Ok(())
}

/// The outputs after [`write_outputs`]: each proposal's count of rejections, the rejecters of every
/// proposal in order, and whether each proposal is approved and past its time lock.
fn write_vote_outputs(
    build: &mut Build<'_>,
    open: &[Open],
    settings: &Settings<'_>,
    clock: &Clock,
) -> core::result::Result<(), Stop> {
    build.output_count(open.len())?;
    for proposal in open {
        let count = u16::try_from(proposal.rejected.len()).map_err(|_| Refusal::BadAccount)?;
        build.output(&count.to_le_bytes());
    }

    build.output_count(open.iter().map(|proposal| proposal.rejected.len()).sum())?;
    open.iter().flat_map(|proposal| &proposal.rejected).for_each(|rejecter| build.output(rejecter));

    build.output_count(open.len())?;
    for proposal in open {
        let executable = proposal.approved_at.is_some_and(|approved_at| {
            clock.unix_timestamp.saturating_sub(approved_at) >= i64::from(settings.time_lock)
        });
        build.output(&[u8::from(executable)]);
    }

    Ok(())
}
