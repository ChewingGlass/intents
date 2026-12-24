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
use intents_builder::outputs;
use intents_builder::{Build, Column, Flattened};
use intents_engine::find_program_address;
use pinocchio::account::AccountView;

use crate::batch::Batch;
use crate::config::ConfigTransaction;
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{
    settings, Multisig, Proposal, Settings, StoredTransaction, VaultTransaction, ACTIVE, APPROVED, CANCELLED,
    SEED_PREFIX, SEED_PROPOSAL, SEED_TRANSACTION, SQUADS,
};

/// The most recent transactions that the read looks at.
pub const PROPOSAL_WINDOW: u64 = 20;
/// The words of a config change that `ConfigTransaction` cannot read, such as a spending limit.
const UNREAD_CHANGE: &str =
    "a change of the multisig that this list cannot read; it can change members, the threshold or spending limits";
const BATCH: &str = "a batch, whose transactions this list does not show";
const UNREAD_TRANSACTION: &str = "a transaction of a kind that this list cannot read";

#[derive(Accounts)]
pub struct ReadProposalsV2 {
    pub multisig: Loaded<Multisig>,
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
    /// The proposal is approved and past the multisig's time lock.
    executable: bool,
    transaction: Address,
    change: String,
}

fn read_proposals(build: &mut Build<'_>, multisig: &Loaded<Multisig>, clock: &Clock) -> core::result::Result<(), Stop> {
    let data = multisig.data()?;
    let settings = settings(&data)?;
    let first = settings.transaction_index.saturating_sub(PROPOSAL_WINDOW).saturating_add(1);

    let indexes: Vec<u64> = (first..=settings.transaction_index).collect();
    let addresses = indexes
        .iter()
        .map(|index| proposal_accounts(multisig.address(), *index))
        .collect::<core::result::Result<Vec<_>, Refusal>>()?
        .concat();

    let accounts = build.require_accounts(&addresses)?;

    let open = indexes
        .iter()
        .zip(accounts.as_chunks::<2>().0)
        .filter_map(|(index, [proposal, transaction])| open_proposal(*index, proposal, transaction, &settings, clock))
        .collect::<Vec<_>>();

    let outputs = ProposalsOutputs {
        first_index: first,
        indexes: Column { rows: &open, item: |proposal| proposal.index },
        statuses: Column { rows: &open, item: |proposal| proposal.status },
        approval_counts: vote_counts(&open, |proposal| &proposal.approved)?,
        approvers: Flattened { rows: &open, items: |proposal| &proposal.approved },
        transactions: Column { rows: &open, item: |proposal| proposal.transaction },
        changes: Column { rows: &open, item: |proposal| proposal.change.as_str() },
        rejection_counts: vote_counts(&open, |proposal| &proposal.rejected)?,
        rejecters: Flattened { rows: &open, items: |proposal| &proposal.rejected },
        cancellation_counts: vote_counts(&open, |proposal| &proposal.cancelled)?,
        cancellers: Flattened { rows: &open, items: |proposal| &proposal.cancelled },
        executable: Column { rows: &open, item: |proposal| proposal.executable },
    };

    Ok(build.outputs(&outputs)?)
}

outputs! {
    /// The outputs of `multisig.proposals`.
    struct ProposalsOutputs<'a> {
        first_index: u64,
        indexes: Column<'a, Open, u64>,
        statuses: Column<'a, Open, &'static str>,
        approval_counts: Vec<u16>,
        approvers: Flattened<'a, Open, [u8; 32]>,
        transactions: Column<'a, Open, Address>,
        changes: Column<'a, Open, &'a str>,
        rejection_counts: Vec<u16>,
        rejecters: Flattened<'a, Open, [u8; 32]>,
        cancellation_counts: Vec<u16>,
        cancellers: Flattened<'a, Open, [u8; 32]>,
        executable: Column<'a, Open, bool>,
    }
}

/// Each proposal's count of voters of one kind.
#[inline(never)]
fn vote_counts(open: &[Open], voters: fn(&Open) -> &[[u8; 32]]) -> core::result::Result<Vec<u16>, Refusal> {
    open.iter().map(|proposal| u16::try_from(voters(proposal).len()).map_err(|_| Refusal::BadAccount)).collect()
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
fn open_proposal(
    index: u64,
    proposal: &AccountView,
    transaction: &AccountView,
    settings: &Settings<'_>,
    clock: &Clock,
) -> Option<Open> {
    account::data::<StoredTransaction>(proposal)?;

    let data = account::data::<Proposal>(proposal);
    let read = data.as_ref().and_then(|data| Proposal::read(data).ok()).filter(|read| read.status <= CANCELLED);
    let config = account::data::<ConfigTransaction>(transaction).is_some();
    let status = match read.as_ref().map(|read| read.status) {
        None => "unknown",
        Some(ACTIVE) if index > settings.stale_transaction_index => "active",
        Some(APPROVED) if index > settings.stale_transaction_index || !config => "approved",
        Some(_) => return None,
    };

    Some(Open {
        index,
        status,
        approved: read.as_ref().map_or_else(Vec::new, |read| read.approved.to_vec()),
        rejected: read.as_ref().map_or_else(Vec::new, |read| read.rejected.to_vec()),
        cancelled: read.as_ref().map_or_else(Vec::new, |read| read.cancelled.to_vec()),
        executable: read
            .as_ref()
            .filter(|read| read.status == APPROVED)
            .and_then(|read| read.status_since)
            .is_some_and(|approved_at| {
                clock.unix_timestamp.saturating_sub(approved_at) >= i64::from(settings.time_lock)
            }),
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

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(ProposalsOutputs::FIELDS, "chewing.glass/multisig.proposals");
    }
}
