//! The builder of the Squads v4 implementations of `chewing.glass/multisig.*` (`DESIGN.md`, 4.7). Each
//! returns the Squads v4 instructions of one action: a new multisig (`instructions/build_create_v1.rs`),
//! a proposal of a stated intent (`instructions/build_propose_v1.rs`), or a vote on a stored
//! transaction (`instructions/vote.rs`). Three reads return a multisig's state, its open proposals,
//! and the intent that a stored transaction holds (`instructions/read_*.rs`).
//! The implementation derives the transaction and the proposal from the multisig and the index, so
//! the builder only reads them, and it refuses an action that Squads would refuse.
//!
//! A proposal stores a check before the intent's instructions (`instructions/verify_intent_v1.rs`),
//! which Squads runs when it executes the transaction.

use anchor_lang::prelude::*;

extern crate alloc;

mod checks_output;
mod compile;
mod config;
mod error;
mod instructions;
mod message;
mod refusal;
mod segments;
mod squads;

pub use error::VerifyError;
pub use instructions::*;
pub use refusal::Refusal;
pub use squads::SQUADS;

use crate::instructions::vote::Vote;

declare_id!("Sqbdxhm8iPDKepzu9rwNCFLevBeZjB1oSDZhFouLYBr");

#[program]
pub mod squads_builder {
    use super::*;

    pub fn build_create_v1(ctx: &mut Context<BuildCreateV1>, args: BuildCreateV1Args<'_>) -> Result<()> {
        instructions::build_create_v1::handler(ctx, args)
    }

    pub fn build_propose_v1(ctx: &mut Context<BuildProposeV1>, args: BuildProposeV1Args<'_>) -> Result<()> {
        instructions::build_propose_v1::handler(ctx, args)
    }

    pub fn build_approve_v1(ctx: &mut Context<BuildVoteV1>, args: BuildVoteV1Args<'_>) -> Result<()> {
        instructions::vote::handler(ctx, Vote::ApproveTransaction, args)
    }

    pub fn build_execute_v1(ctx: &mut Context<BuildVoteV1>, args: BuildVoteV1Args<'_>) -> Result<()> {
        instructions::vote::handler(ctx, Vote::ExecuteTransaction, args)
    }

    pub fn build_approve_config_v1(ctx: &mut Context<BuildVoteV1>, args: BuildVoteV1Args<'_>) -> Result<()> {
        instructions::vote::handler(ctx, Vote::ApproveConfig, args)
    }

    /// Squads' `proposal_reject` takes a vault and a config transaction alike, so one rejection
    /// serves both.
    pub fn build_reject_v1(ctx: &mut Context<BuildVoteV1>, args: BuildVoteV1Args<'_>) -> Result<()> {
        instructions::vote::handler(ctx, Vote::Reject, args)
    }

    /// Squads' `proposal_cancel` takes a vault and a config transaction alike, so one cancellation
    /// serves both.
    pub fn build_cancel_v1(ctx: &mut Context<BuildVoteV1>, args: BuildVoteV1Args<'_>) -> Result<()> {
        instructions::vote::handler(ctx, Vote::Cancel, args)
    }

    pub fn verify_intent_v1(ctx: &mut Context<VerifyIntentV1>, args: VerifyIntentV1Args<'_>) -> Result<()> {
        instructions::verify_intent_v1::handler(ctx, args)
    }

    pub fn build_execute_config_v1(ctx: &mut Context<BuildVoteV1>, args: BuildVoteV1Args<'_>) -> Result<()> {
        instructions::vote::handler(ctx, Vote::ExecuteConfig, args)
    }

    pub fn read_multisig_v1(ctx: &mut Context<ReadMultisigV1>, args: ReadMultisigV1Args<'_>) -> Result<()> {
        instructions::read_multisig_v1::handler(ctx, args)
    }

    pub fn read_proposals_v1(ctx: &mut Context<ReadProposalsV1>, args: ReadProposalsV1Args<'_>) -> Result<()> {
        instructions::read_proposals_v1::handler(ctx, args, instructions::read_proposals_v1::Outputs::V1)
    }

    pub fn read_proposals_v2(ctx: &mut Context<ReadProposalsV1>, args: ReadProposalsV1Args<'_>) -> Result<()> {
        instructions::read_proposals_v1::handler(ctx, args, instructions::read_proposals_v1::Outputs::V2(Clock::get()?))
    }

    pub fn read_stored_intent_v2(
        ctx: &mut Context<ReadStoredIntentV2>,
        args: ReadStoredIntentV2Args<'_>,
    ) -> Result<()> {
        instructions::read_stored_intent_v2::handler(ctx, args)
    }
}
