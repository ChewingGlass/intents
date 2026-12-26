//! `read_stored_intent_v3`: the intent of the `registry.execute` that a vault transaction stores, and
//! the instruction data of that `execute`, for the `multisig.storedIntent` read. Each starts with the
//! addresses of the step's two version accounts, because the data does not name its documents. A
//! vote states the data as its nested call, and the vote's builder hashes the stored data again. A
//! stored message that loads keys from lookup tables takes a `MoreAccounts` round for them.

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::outputs;
use intents_builder::Build;

use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{fields, Multisig, VaultTransaction, SEED_PREFIX, SEED_TRANSACTION, SQUADS};
use crate::vault_execute::StoredForm;

#[derive(Accounts)]
#[instruction(_transaction_index: u64)]
pub struct ReadStoredIntentV3 {
    pub multisig: Loaded<Multisig>,
    #[account(
        seeds = [SEED_PREFIX, multisig.address().as_ref(), SEED_TRANSACTION, &_transaction_index.to_le_bytes()],
        bump,
        seeds::program = SQUADS,
    )]
    pub transaction: Loaded<VaultTransaction<'static>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadStoredIntentV3Args<'a> {
    pub transaction_index: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadStoredIntentV3>, args: ReadStoredIntentV3Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(read_stored_intent(&mut build, &ctx.accounts), build)
}

outputs! {
    /// The outputs of `multisig.storedIntent`.
    struct StoredIntentOutputs<'a> {
        intent: &'a [u8],
        execute: &'a [u8],
    }
}

fn read_stored_intent(build: &mut Build<'_>, accounts: &ReadStoredIntentV3) -> core::result::Result<(), Stop> {
    let data = accounts.transaction.data()?;
    let stored = VaultTransaction::read(fields(&data))?;

    let forms = StoredForm::read_all(build, &[stored.message], &stored.vault()?)?;
    let execute = forms.first().and_then(|form| form.execute.as_ref()).ok_or(Refusal::Unchecked)?;

    Ok(build.outputs(&StoredIntentOutputs { intent: &execute.intent(), execute: &execute.call() })?)
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(StoredIntentOutputs::FIELDS, "chewing.glass/multisig.storedIntent");
    }
}
