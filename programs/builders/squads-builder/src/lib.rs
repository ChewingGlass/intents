//! The builder of the Squads v4 implementations of `chewing.glass/multisig.*` (`DESIGN.md`, 4.7). Each
//! returns the Squads v4 instructions of one action: a new multisig (`instructions/build_create_v1.rs`),
//! a proposal of a stated intent (`instructions/build_propose_v1.rs`), an addition of one to a batch
//! (`instructions/build_add_to_batch_v1.rs`), or a vote on a stored transaction or batch
//! (`instructions/vote.rs`). Five reads return a multisig's state, its open proposals, how far a batch
//! is, and the intents that a stored transaction or batch holds (`instructions/read_*.rs`).
//!
//! An approval of a batch also returns `record_review` and `close_review`, two instructions of this
//! program that keep how far a member reviewed the batch (`review.rs`).
//!
//! The implementation derives the transaction and the proposal from the multisig and the index, so
//! the builder only reads them, and it refuses an action that Squads would refuse.
//!
//! A proposal stores one instruction, the `registry.execute` of the stated intent
//! (`vault_execute.rs`), which Squads runs when it executes the transaction.

use anchor_lang::prelude::*;

extern crate alloc;

mod batch;
mod config;
mod instructions;
mod message;
mod new_message;
mod refusal;
pub mod review;
mod squads;
mod vault_execute;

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

    pub fn build_add_to_batch_v1(ctx: &mut Context<BuildAddToBatchV1>, args: BuildAddToBatchV1Args<'_>) -> Result<()> {
        instructions::build_add_to_batch_v1::handler(ctx, args)
    }

    pub fn build_approve_v1(ctx: &mut Context<BuildVoteV1>, args: BuildVoteV1Args<'_>) -> Result<()> {
        instructions::vote::handler(ctx, Vote::ApproveTransaction, args)
    }

    pub fn build_execute_v1(ctx: &mut Context<BuildVoteV1>, args: BuildVoteV1Args<'_>) -> Result<()> {
        instructions::vote::handler(ctx, Vote::ExecuteTransaction, args)
    }

    pub fn build_approve_batch_v1(ctx: &mut Context<BuildVoteV1>, args: BuildApproveBatchV1Args<'_>) -> Result<()> {
        let vote = Vote::ApproveBatch { first: args.first, last: args.last };
        let args = BuildVoteV1Args { transaction_index: args.transaction_index, bumps: args.bumps };

        instructions::vote::handler(ctx, vote, args)
    }

    pub fn record_review(ctx: &mut Context<RecordReview>, args: RecordReviewArgs) -> Result<()> {
        instructions::record_review::handler(ctx, args)
    }

    pub fn close_review(ctx: &mut Context<CloseReview>) -> Result<()> {
        instructions::close_review::handler(ctx)
    }

    pub fn build_execute_batch_v1(ctx: &mut Context<BuildVoteV1>, args: BuildExecuteBatchV1Args<'_>) -> Result<()> {
        let vote = Vote::ExecuteBatch { number: args.transaction_number };
        let args = BuildVoteV1Args { transaction_index: args.transaction_index, bumps: args.bumps };

        instructions::vote::handler(ctx, vote, args)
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

    pub fn build_execute_config_v1(ctx: &mut Context<BuildVoteV1>, args: BuildVoteV1Args<'_>) -> Result<()> {
        instructions::vote::handler(ctx, Vote::ExecuteConfig, args)
    }

    pub fn read_multisig_v1(ctx: &mut Context<ReadMultisigV1>, args: ReadMultisigV1Args<'_>) -> Result<()> {
        instructions::read_multisig_v1::handler(ctx, args)
    }

    pub fn read_proposals_v2(ctx: &mut Context<ReadProposalsV2>, args: ReadProposalsV2Args<'_>) -> Result<()> {
        instructions::read_proposals_v2::handler(ctx, args)
    }

    pub fn read_batch_v1(ctx: &mut Context<ReadBatchV1>, args: ReadBatchV1Args<'_>) -> Result<()> {
        instructions::read_batch_v1::handler(ctx, args)
    }

    pub fn read_batch_part_v1(ctx: &mut Context<ReadBatchPartV1>, args: ReadBatchPartV1Args<'_>) -> Result<()> {
        instructions::read_batch_part_v1::handler(ctx, args)
    }

    pub fn read_stored_intent_v3(
        ctx: &mut Context<ReadStoredIntentV3>,
        args: ReadStoredIntentV3Args<'_>,
    ) -> Result<()> {
        instructions::read_stored_intent_v3::handler(ctx, args)
    }
}
