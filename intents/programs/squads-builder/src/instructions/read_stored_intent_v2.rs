//! `read_stored_intent_v2`: the intent that a vault transaction's first stored check holds, the vault
//! that pays its rent, and the hash of the stored segments' instructions in message form, for the
//! `multisig.storedIntent` read (spec 1.11). A vote takes the intent and the vault as its witness,
//! and the vote's builder still hashes the stored instructions that the witness must build. A stored
//! message that loads keys from lookup tables takes a `MoreAccounts` round for them.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_builder::Build;
use sdp_intents_spec::Address as SpecAddress;
use squads_builder_layout::ExpandedCheck;

use crate::instructions::vote::loaded;
use crate::message::StoredMessage;
use crate::refusal::{finish, Refusal, Stop};
use crate::segments::{coverage, read_checks, Coverage};
use crate::squads::{VaultTransaction, SQUADS};

#[derive(Accounts)]
pub struct ReadStoredIntentV2 {
    #[account(owner = SQUADS)]
    pub multisig: UncheckedAccount,
    #[account(owner = SQUADS)]
    pub transaction: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadStoredIntentV2Args<'a> {
    pub transaction_index: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadStoredIntentV2>, args: ReadStoredIntentV2Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <ReadStoredIntentV2 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    finish(read_stored_intent(&mut build, &ctx.accounts, args.transaction_index), build)
}

/// The intent, then the vault, then the instructions' hash.
fn read_stored_intent(
    build: &mut Build<'_>,
    accounts: &ReadStoredIntentV2,
    transaction_index: u64,
) -> core::result::Result<(), Stop> {
    let data = accounts.transaction.account().try_borrow()?;
    let stored = VaultTransaction::read(&data)?;
    let ours = stored.multisig == accounts.multisig.address().as_array() && stored.index == transaction_index;

    if !ours {
        return Err(Refusal::WrongTransaction.into());
    }

    let transaction = SpecAddress(accounts.transaction.address().to_bytes());
    let binding = stored.binding_signer(&transaction).ok();
    let vault = stored.vault()?;
    let Some(message) = loaded(build, StoredMessage::read(stored.message)?)? else { return Ok(()) };
    let instructions = message.instructions()?;

    let Coverage::Checked(segments) = coverage(&instructions, binding.as_ref())? else {
        return Err(Refusal::Unchecked.into());
    };

    let first = segments.first().and_then(|segment| instructions.get(segment.check)).ok_or(Refusal::BadCheck)?;
    let first_accounts: Vec<SpecAddress> = first.accounts.iter().map(|key| key.address).collect();
    let expanded = ExpandedCheck::read(first.data, &first_accounts).map_err(|_| Refusal::BadCheck)?;
    let check = expanded.check().map_err(|_| Refusal::BadCheck)?;

    build.output_bytes(check.witness_intent())?;
    build.output(&vault.0);

    let spans: Vec<_> = read_checks(&instructions, &segments)?.into_iter().map(|check| check.stated).collect();
    build.output_bytes(&message.stated_instructions_hash(&spans)?)?;

    Ok(())
}
