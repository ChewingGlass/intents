//! `read_stored_intent_v3`: the intent of the `registry.execute` that a vault transaction stores, and
//! the instruction data of that `execute`, for the `multisig.storedIntent` read. A vote states the
//! data as its nested call, and the vote's builder hashes the stored data again. A stored message
//! that loads keys from lookup tables takes a `MoreAccounts` round for them.

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::Build;

use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{NamedTransaction, Reader, Settings, VaultTransaction};
use crate::vault_execute::StoredForm;

#[derive(Accounts)]
pub struct ReadStoredIntentV3 {
    pub multisig: Loaded<Settings<'static>>,
    pub transaction: Loaded<VaultTransaction<'static>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadStoredIntentV3Args<'a> {
    pub transaction_index: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadStoredIntentV3>, args: ReadStoredIntentV3Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(read_stored_intent(&mut build, &ctx.accounts, args.transaction_index), build)
}

/// The outputs of `multisig.storedIntent`.
#[derive(AnchorSerialize)]
struct StoredIntentOutputs<'a> {
    intent: &'a [u8],
    execute: &'a [u8],
}

fn read_stored_intent(
    build: &mut Build<'_>,
    accounts: &ReadStoredIntentV3,
    transaction_index: u64,
) -> core::result::Result<(), Stop> {
    let data = accounts.transaction.data()?;
    let stored = VaultTransaction::read(Reader::fields(&data))?;
    let named = NamedTransaction { multisig: accounts.multisig.address(), index: transaction_index };
    named.require(stored.multisig, stored.index)?;

    let forms = StoredForm::read_all(build, &[stored.message], &stored.vault()?)?;
    let execute = forms.first().and_then(|form| form.execute.as_ref()).ok_or(Refusal::Unchecked)?;

    Ok(build.outputs(&StoredIntentOutputs { intent: execute.intent(), execute: execute.data })?)
}
