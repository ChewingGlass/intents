//! `close_review`: closes a member's review of a batch and sends its rent to the recipient that the
//! member names. The part that casts the vote ends with it. It has no condition on the proposal,
//! because a member who loses a count only reads the batch again.

use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;

use crate::review::{ReviewV1, REVIEW_SEED};

#[derive(Accounts)]
pub struct CloseReview {
    #[account(mut)]
    pub recipient: SystemAccount,
    pub member: Signer,
    pub proposal: AddressOnly,
    #[account(
        mut,
        close = recipient,
        seeds = [REVIEW_SEED, proposal.address().as_ref(), member.address().as_ref()],
        bump,
    )]
    pub review: Account<ReviewV1>,
}

pub(crate) fn handler(_ctx: &mut Context<CloseReview>) -> Result<()> {
    Ok(())
}
