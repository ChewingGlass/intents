use anchor_lang::prelude::*;
use intents_builder::{Build, Meta};

use crate::BuildTransferV1;

#[derive(Accounts)]
pub struct LogAccountsV1 {}

/// Logs each account that the call passes: its position, the first 4 bytes of its address, then 1
/// or 0 for the signer and the writable flag. A runtime log holds 10,000 bytes, so a call of 128
/// accounts fits only with short lines.
#[allow(clippy::disallowed_methods, reason = "the log states the roles that the call gave")]
pub(crate) fn log_accounts(ctx: &mut Context<LogAccountsV1>) -> Result<()> {
    for (position, view) in ctx.remaining_accounts().iter().enumerate() {
        let prefix = view.address().as_array().first_chunk::<4>().copied().unwrap_or_default();
        // allow-account-check: the log states the roles that the call gave
        let roles = (u8::from(view.is_signer()), u8::from(view.is_writable()));
        msg!("account {} {:08x} {}{}", position, u32::from_be_bytes(prefix), roles.0, roles.1);
    }

    Ok(())
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildLoggedCallV1Args<'a> {
    pub count: u8,
    pub bumps: &'a [u8],
}

/// One call of `log_accounts_v1` with `count` accounts: `from` as a writable signer at each even
/// position, and `to` as writable at each odd position.
pub(crate) fn build_logged_call(ctx: &mut Context<BuildTransferV1>, args: BuildLoggedCallV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let pair = [Meta::writable_signer(ctx.accounts.from.address()), Meta::writable(ctx.accounts.to.address())];
    let accounts = pair.iter().cycle().take(usize::from(args.count));
    build.instruction_with_data(&crate::ID, accounts, crate::instruction::LogAccountsV1::DISCRIMINATOR.to_vec())?;

    Ok(build.finish()?)
}
