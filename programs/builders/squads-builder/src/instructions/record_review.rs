//! `record_review`: records that a member read the transactions `first..=last` of a batch.
//! `build_approve_batch_v1` returns it, so a Vector member signs it only under a text that states
//! those transactions.

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;

use crate::review::{ReviewError, ReviewV1, REVIEW_SEED};
use crate::squads::{Proposal, ACTIVE};

/// `init_if_needed` creates a missing review with a count of 0. A member who closes the review and
/// records again therefore starts from the first transaction, and gains nothing.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_args: RecordReviewArgs)]
pub struct RecordReview {
    #[account(mut)]
    pub payer: Signer,
    pub member: Signer,
    #[account(constraint = takes_votes(&proposal)? @ ReviewError::NotActive)]
    pub proposal: Loaded<Proposal<'static>>,
    #[account(
        init_if_needed,
        payer = payer,
        seeds = [REVIEW_SEED, proposal.address().as_ref(), member.address().as_ref()],
        bump,
        constraint = review.count.get().checked_add(1) == Some(_args.first) @ ReviewError::OutOfOrder,
    )]
    pub review: Account<ReviewV1>,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct RecordReviewArgs {
    pub first: u32,
    pub last: u32,
}

pub(crate) fn handler(ctx: &mut Context<RecordReview>, args: RecordReviewArgs) -> Result<()> {
    ctx.accounts.review.count = PodU32::from(args.last);

    Ok(())
}

fn takes_votes(proposal: &Loaded<Proposal<'static>>) -> Result<bool> {
    let data = proposal.data()?;
    let proposal = Proposal::read(&data).map_err(|_| ProgramError::InvalidAccountData)?;

    Ok(proposal.status == ACTIVE)
}
