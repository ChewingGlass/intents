use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;
use intents_builder::{Build, Meta};

use crate::instructions::transfer::{transfer_data, BuildTransferV1, BuildTransferV1Args};

/// A builder instruction that only names an account. It changes nothing.
#[derive(Accounts)]
pub struct NoteV1 {
    pub account: AddressOnly,
}

/// Names `from` without the signer role twice: once in an instruction of its own, and once after
/// the signer entry of the transfer.
pub(crate) fn build_named_twice_transfer(
    ctx: &mut Context<BuildTransferV1>,
    args: BuildTransferV1Args<'_>,
) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildTransferV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;
    let from = ctx.accounts.from.address();

    build.instruction(&crate::ID, &[Meta::readonly(from)], crate::instruction::NoteV1::DISCRIMINATOR)?;

    let accounts = [Meta::writable_signer(from), Meta::writable(ctx.accounts.to.address()), Meta::readonly(from)];
    build.instruction(&System::id(), &accounts, &transfer_data(args.amount))?;

    Ok(build.finish()?)
}

/// Names `from` and `to` without the signer role. The section signs `from`, because it signs the intent.
pub(crate) fn build_unsigned_transfer(ctx: &mut Context<BuildTransferV1>, args: BuildTransferV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildTransferV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;
    let accounts = [Meta::writable(ctx.accounts.from.address()), Meta::writable(ctx.accounts.to.address())];
    build.instruction(&System::id(), &accounts, &transfer_data(args.amount))?;

    Ok(build.finish()?)
}
