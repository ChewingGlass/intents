//! `read_batch_v1`: how far a batch is, for the `multisig.batch` read. An addition, an approval and an
//! execution each state the number of the transaction that they start with.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::Build;

use crate::batch::Batch;
use crate::refusal::{finish, Refusal, Stop};
use crate::review::ReviewV1;
use crate::squads::{Reader, Settings};

#[derive(Accounts)]
pub struct ReadBatchV1 {
    pub multisig: Loaded<Settings<'static>>,
    pub member: AddressOnly,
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
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ReadBatchV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;

    finish(read_batch(&mut build, &ctx.accounts, args.transaction_index), build)
}

/// The number that the next added transaction takes, the number of the transaction that executes
/// next, which is 0 when nothing is left, then the number of the first transaction that the member
/// did not review.
fn read_batch(build: &mut Build<'_>, accounts: &ReadBatchV1, transaction_index: u64) -> core::result::Result<(), Stop> {
    let data = accounts.batch.data()?;
    let batch = Batch::read(&data)?;
    batch.require(accounts.multisig.address(), transaction_index)?;

    let review = accounts.review.data_created();
    let reviewed = review.map_or(Ok(0), |review| Reader::fields(&review).u32())?;

    build.output(&batch.next_to_add()?.to_le_bytes());
    build.output(&batch.next_to_execute().unwrap_or_default().to_le_bytes());
    build.output(&reviewed.checked_add(1).ok_or(Refusal::BadAccount)?.to_le_bytes());

    Ok(())
}
