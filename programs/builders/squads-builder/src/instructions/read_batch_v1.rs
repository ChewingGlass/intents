//! `read_batch_v1`: how far a batch is, for the `multisig.batch` read. An addition, an approval and an
//! execution each state the number of the transaction that they start with.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::outputs;
use intents_builder::Build;

use crate::batch::Batch;
use crate::refusal::{finish, Refusal, Stop};
use crate::review::ReviewV1;
use crate::squads::{fields, Multisig, SEED_PREFIX, SEED_TRANSACTION, SQUADS};

#[derive(Accounts)]
#[instruction(_transaction_index: u64)]
pub struct ReadBatchV1 {
    pub multisig: Loaded<Multisig>,
    pub member: AddressOnly,
    #[account(
        seeds = [SEED_PREFIX, multisig.address().as_ref(), SEED_TRANSACTION, &_transaction_index.to_le_bytes()],
        bump,
        seeds::program = SQUADS,
    )]
    pub batch: Loaded<Batch<'static>>,
    /// The implementation derives `review` from it.
    pub proposal: AddressOnly,
    pub review: Loaded<Option<ReviewV1>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadBatchV1Args<'a> {
    pub transaction_index: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadBatchV1>, args: ReadBatchV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(read_batch(&mut build, &ctx.accounts), build)
}

outputs! {
    /// The outputs of `multisig.batch`. The next execution is 0 when nothing is left.
    struct BatchOutputs {
        next_number: u32,
        next_execution: u32,
        next_review: u32,
    }
}

fn read_batch(build: &mut Build<'_>, accounts: &ReadBatchV1) -> core::result::Result<(), Stop> {
    let data = accounts.batch.data()?;
    let batch = Batch::read(&data)?;

    let review = accounts.review.data_created();
    let reviewed = review.map_or(Ok(0), |review| fields(&review).u32()).map_err(Refusal::from)?;

    let outputs = BatchOutputs {
        next_number: batch.next_to_add()?,
        next_execution: batch.next_to_execute().unwrap_or_default(),
        next_review: reviewed.checked_add(1).ok_or(Refusal::BadAccount)?,
    };

    Ok(build.outputs(&outputs)?)
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(BatchOutputs::FIELDS, "chewing.glass/multisig.batch");
    }
}
