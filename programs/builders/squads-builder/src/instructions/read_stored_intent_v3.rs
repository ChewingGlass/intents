//! `read_stored_intent_v3`: the intent of the `registry.execute` that a vault transaction stores, and
//! the instruction data of that `execute`, for the `multisig.storedIntent` read. A vote states the
//! data as its nested call, and the vote's builder hashes the stored data again. A stored message
//! that loads keys from lookup tables takes a `MoreAccounts` round for them.

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::Build;

use crate::instructions::vote::loaded;
use crate::message::StoredMessage;
use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{Reader, Settings, VaultTransaction};
use crate::vault_execute::VaultExecute;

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
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <ReadStoredIntentV3 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;

    finish(read_stored_intent(&mut build, &ctx.accounts, args.transaction_index), build)
}

/// The intent, then the data of the stored `execute`.
fn read_stored_intent(
    build: &mut Build<'_>,
    accounts: &ReadStoredIntentV3,
    transaction_index: u64,
) -> core::result::Result<(), Stop> {
    let data = accounts.transaction.data()?;
    let stored = VaultTransaction::read(Reader::fields(&data))?;
    let ours = stored.multisig == accounts.multisig.address().as_array() && stored.index == transaction_index;

    if !ours {
        return Err(Refusal::WrongTransaction.into());
    }

    let message = loaded(build, StoredMessage::read(stored.message)?)?;
    let execute = VaultExecute::stored(&message.instructions()?, &stored.vault()?).ok_or(Refusal::Unchecked)?;

    build.output_bytes(execute.intent())?;
    build.output_bytes(execute.data)?;

    Ok(())
}
