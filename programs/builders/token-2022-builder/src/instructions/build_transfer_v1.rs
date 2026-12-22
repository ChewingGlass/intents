use alloc::string::String;

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::refusal::finish;
use intents_builder::token2022::{transfer_checked, Token2022State, TransferAccounts, UncheckedDataAccount};
use intents_builder::Build;

/// The implementation's accounts, all readonly. The ATAs are those of Token-2022.
#[derive(Accounts)]
pub struct BuildTransferV1 {
    pub mint: Loaded<Token2022State>,
    pub from: UncheckedDataAccount,
    pub to: AddressOnly,
    pub source: Loaded<Option<Token2022State>>,
    pub destination: Loaded<Option<Token2022State>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildTransferV1Args<'a> {
    pub amount: u64,
    pub memo: Option<String>,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildTransferV1>, args: BuildTransferV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildTransferV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;
    let accounts = TransferAccounts {
        mint: &ctx.accounts.mint,
        from: &ctx.accounts.from,
        to: &ctx.accounts.to,
        source: &ctx.accounts.source,
        destination: &ctx.accounts.destination,
    };

    finish(transfer_checked(&mut build, &accounts, args.amount, args.memo.as_deref()), build)
}
