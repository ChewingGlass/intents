use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;
use intents_builder::{Build, Meta};

#[derive(Accounts)]
pub struct BuildCallV1 {
    pub program: AddressOnly,
    pub account: AddressOnly,
}

/// `data` is the instruction data of the call.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildCallV1Args<'a> {
    pub data: &'a [u8],
    pub bumps: &'a [u8],
}

pub(crate) fn build_call(ctx: &mut Context<BuildCallV1>, args: BuildCallV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let accounts = [Meta::readonly(ctx.accounts.account.address())];
    build.instruction(ctx.accounts.program.address(), &accounts, args.data)?;
    build.output_bytes(&[])?;

    Ok(build.finish()?)
}
