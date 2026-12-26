//! `read_batch_part_v1`: what the transactions `first..=last` of a batch store, for the
//! `multisig.batch.part` read. A part of an approval states each `execute` as its nested calls. Each
//! output starts with the addresses of the step's two version accounts. A stored message of another
//! form reads as an empty `execute`.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::outputs;
use intents_builder::Build;

use crate::batch::{Batch, BatchTransaction};
use crate::refusal::{finish, Stop};
use crate::squads::{Multisig, SEED_PREFIX, SEED_TRANSACTION, SQUADS};
use crate::vault_execute::{StoredForm, VaultExecute};

#[derive(Accounts)]
#[instruction(_transaction_index: u64)]
pub struct ReadBatchPartV1 {
    pub multisig: Loaded<Multisig>,
    #[account(
        seeds = [SEED_PREFIX, multisig.address().as_ref(), SEED_TRANSACTION, &_transaction_index.to_le_bytes()],
        bump,
        seeds::program = SQUADS,
    )]
    pub batch: Loaded<Batch<'static>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadBatchPartV1Args<'a> {
    pub transaction_index: u64,
    pub first: u32,
    pub last: u32,
    pub bumps: &'a [u8],
}

outputs! {
    /// The outputs of `multisig.batch.part`.
    struct PartOutputs<'a> {
        executes: Vec<&'a [u8]>,
    }
}

pub(crate) fn handler(ctx: &mut Context<ReadBatchPartV1>, args: ReadBatchPartV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(read_batch_part(&mut build, &ctx.accounts, &args), build)
}

fn read_batch_part(
    build: &mut Build<'_>,
    accounts: &ReadBatchPartV1,
    args: &ReadBatchPartV1Args<'_>,
) -> core::result::Result<(), Stop> {
    let data = accounts.batch.data()?;
    let batch = Batch::read(&data)?;

    let transactions = batch.transactions(build, args.first..=args.last)?;
    let messages = transactions.iter().map(BatchTransaction::message).collect::<core::result::Result<Vec<_>, _>>()?;
    let forms = StoredForm::read_all(build, &messages, &batch.vault()?)?;
    let calls: Vec<Vec<u8>> =
        forms.iter().map(|form| form.execute.as_ref().map_or_else(Vec::new, VaultExecute::call)).collect();
    let executes = calls.iter().map(Vec::as_slice).collect();

    Ok(build.outputs(&PartOutputs { executes })?)
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(PartOutputs::FIELDS, "chewing.glass/multisig.batch.part");
    }
}
