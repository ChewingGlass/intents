use alloc::string::String;

use anchor_lang::prelude::*;
use sdp_intents_builder::refusal::finish;
use sdp_intents_builder::token2022::{transfer_checked, TransferAccounts};
use sdp_intents_builder::Build;

/// The implementation's accounts, all readonly. The ATAs are those of Token-2022.
#[derive(Accounts)]
pub struct BuildTransferV1 {
    pub mint: UncheckedAccount,
    pub from: UncheckedAccount,
    pub to: UncheckedAccount,
    pub source: UncheckedAccount,
    pub destination: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildTransferV1Args<'a> {
    pub amount: u64,
    pub memo: Option<String>,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildTransferV1>, args: BuildTransferV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildTransferV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let accounts = TransferAccounts {
        mint: ctx.accounts.mint.account(),
        from: ctx.accounts.from.account(),
        to: ctx.accounts.to.account(),
        source: ctx.accounts.source.account(),
        destination: ctx.accounts.destination.account(),
    };

    finish(transfer_checked(&mut build, &accounts, args.amount, args.memo.as_deref()), build)
}
