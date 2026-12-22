//! `read_batch_v1`: what a batch stores, for the `multisig.batch` read. An approval states every
//! `execute` as its nested calls, an execution the next one, and an addition needs the next number.
//! A stored message of another form reads as an empty `execute`.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::Build;

use crate::batch::{Batch, BatchTransaction};
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::Settings;
use crate::vault_execute::StoredForm;

#[derive(Accounts)]
pub struct ReadBatchV1 {
    pub multisig: Loaded<Settings<'static>>,
    pub batch: Loaded<Batch<'static>>,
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

/// The number that the next added transaction takes, every stored `execute`, then the number and the
/// `execute` of the transaction that executes next. The number is 0 when nothing is left.
fn read_batch(build: &mut Build<'_>, accounts: &ReadBatchV1, transaction_index: u64) -> core::result::Result<(), Stop> {
    let data = accounts.batch.data()?;
    let batch = Batch::read(&data)?;

    if batch.multisig != accounts.multisig.address().as_array() || batch.index != transaction_index {
        return Err(Refusal::WrongTransaction.into());
    }

    let transactions = batch.transactions(build, batch.numbers())?;
    let messages = transactions.iter().map(BatchTransaction::message).collect::<core::result::Result<Vec<_>, _>>()?;
    let forms = StoredForm::read_all(build, &messages, &batch.vault()?)?;
    let executes: Vec<&[u8]> =
        forms.iter().map(|form| form.execute.as_ref().map_or(&[][..], |execute| execute.data)).collect();
    let next = batch.next_to_execute();
    let next_execute = next.and_then(|number| executes.get(usize::try_from(number).ok()?.checked_sub(1)?));

    build.output(&batch.next_to_add()?.to_le_bytes());
    build.output_count(executes.len())?;
    executes.iter().try_for_each(|execute| build.output_bytes(execute))?;
    build.output(&next.unwrap_or_default().to_le_bytes());
    build.output_bytes(next_execute.copied().unwrap_or_default())?;

    Ok(())
}
