//! `read_proposals_v1`: the open proposals among a multisig's last `PROPOSAL_WINDOW` transactions,
//! for the `multisig.proposals` read interface. It builds no instructions. Round 1 reads the multisig
//! and asks for the proposal and the transaction at each index of the window, and round 2 reads them.
//!
//! A proposal is open when it is active or approved and no later config change made it stale. Squads
//! still executes an approved vault transaction that went stale, so that one is open too.
//!
//! `read_proposals_v2` adds the rejecters of each proposal, and whether its time lock has passed.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::account::AccountView;
use pinocchio::error::ProgramError;
use sdp_intents_builder::Build;
use sdp_intents_engine::find_program_address;
use sdp_intents_spec::Address as SpecAddress;

use crate::config::{is_config_transaction, ConfigTransaction};
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{
    is_vault_transaction, Proposal, Settings, ACTIVE, APPROVED, SEED_PREFIX, SEED_TRANSACTION, SQUADS,
};

/// The most recent transactions that the read looks at.
pub const PROPOSAL_WINDOW: u64 = 20;
const SEED_PROPOSAL: &[u8] = b"proposal";
/// The words of a config change that `ConfigTransaction` cannot read, such as a spending limit.
const UNREAD_CHANGE: &str = "change a spending limit";

#[derive(Accounts)]
pub struct ReadProposalsV1 {
    #[account(owner = SQUADS)]
    pub multisig: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadProposalsV1Args<'a> {
    pub bumps: &'a [u8],
}

/// The outputs of an instruction version. V2 reads the clock for the time lock.
pub(crate) enum Outputs {
    V1,
    V2(Clock),
}

pub(crate) fn handler(
    ctx: &mut Context<ReadProposalsV1>,
    args: ReadProposalsV1Args<'_>,
    outputs: Outputs,
) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ReadProposalsV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let multisig = ctx.accounts.multisig.account();

    finish(read_proposals(&mut build, multisig.address(), &multisig.try_borrow()?, outputs), build)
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
    multisig: &Address,
    data: &[u8],
    outputs: Outputs,
) -> core::result::Result<(), Stop> {
    let settings = Settings::read(data)?;
    let first = settings.transaction_index.saturating_sub(PROPOSAL_WINDOW).saturating_add(1);
    let indexes: Vec<u64> = (first..=settings.transaction_index).collect();
    let addresses = indexes
        .iter()
        .map(|index| proposal_accounts(multisig, *index))
        .collect::<core::result::Result<Vec<_>, Refusal>>()?
        .concat();

    let Some(accounts) = build.require_accounts(&addresses)? else { return Ok(()) };

    let stale_index = settings.stale_transaction_index;
    let open = indexes
        .iter()
        .zip(accounts.as_chunks::<2>().0)
        .map(|(index, [proposal, transaction])| open_proposal(*index, proposal, transaction, stale_index))
        .collect::<core::result::Result<Vec<_>, ProgramError>>()?;

    let open = open.into_iter().flatten().collect::<Vec<_>>();
    write_outputs(build, &open)?;

    match outputs {
        Outputs::V1 => Ok(()),
        Outputs::V2(clock) => write_vote_outputs(build, &open, &settings, &clock),
    }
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

/// The proposal at `index` when it is open. An index whose accounts Squads does not hold, such as
/// an executed transaction that was closed, has none.
fn open_proposal(
    index: u64,
    proposal: &AccountView,
    transaction: &AccountView,
    stale_index: u64,
) -> core::result::Result<Option<Open>, ProgramError> {
    if !proposal.owned_by(&SQUADS) || !transaction.owned_by(&SQUADS) {
        return Ok(None);
    }

    let (proposal_data, transaction_data) = (proposal.try_borrow()?, transaction.try_borrow()?);
    let Ok(read) = Proposal::read(&proposal_data) else { return Ok(None) };
    let vault = is_vault_transaction(&transaction_data);
    let open = match index <= stale_index {
        true => read.status == APPROVED && vault,
        false => read.status == ACTIVE || read.status == APPROVED,
    };

    if !open || read.transaction_index != index {
        return Ok(None);
    }

    let change = match (vault, is_config_transaction(&transaction_data)) {
        (true, _) => String::new(),
        (false, true) => {
            ConfigTransaction::read(&transaction_data).map_or_else(|_| UNREAD_CHANGE.into(), |stored| stored.change)
        }
        (false, false) => return Ok(None),
    };
    let status = match read.status {
        APPROVED => "approved",
        _ => "active",
    };

    Ok(Some(Open {
        index,
        status,
        approved: read.approved.to_vec(),
        rejected: read.rejected.to_vec(),
        approved_at: read.status_since.filter(|_| read.status == APPROVED),
        transaction: *transaction.address(),
        change,
    }))
}

/// The outputs in the interface's order: the indexes, the statuses, each proposal's count of
/// approvals, the approvers of every proposal in order, the transactions, and the config changes.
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

/// The V2 outputs after the V1 outputs: each proposal's count of rejections, the rejecters of every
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
