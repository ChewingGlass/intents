use anchor_lang::prelude::*;
use intents_builder::account::{is_uninitialized, AddressOnly};
use intents_builder::refusal::common::Common;
use intents_builder::refusal::{finish, Stop};
use intents_builder::{Build, BuildError, CreateAccountWithSeed, Meta};

use crate::EXTRA_ACCOUNT;

const SYSTEM_TRANSFER: u32 = 2;
/// The seed of the account that a paid transfer creates from `from`.
const PAID_SEED: &str = "intents-paid-transfer";

#[derive(Accounts)]
pub struct BuildTransferV1 {
    pub from: AddressOnly,
    pub to: AddressOnly,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildTransferV1Args<'a> {
    pub amount: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn build_transfer(ctx: &mut Context<BuildTransferV1>, args: BuildTransferV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildTransferV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;
    let built = transfer(&mut build, &ctx.accounts, args.amount);

    finish(built, build)
}

fn transfer(build: &mut Build<'_>, accounts: &BuildTransferV1, amount: u64) -> core::result::Result<(), Stop<Common>> {
    if amount == 0 {
        return Err(Common::ZeroAmount.into());
    }

    build.require_accounts(&[EXTRA_ACCOUNT])?;

    let metas = [Meta::writable_signer(accounts.from.address()), Meta::writable(accounts.to.address())];

    Ok(build.instruction(&System::id(), &metas, &transfer_data(amount))?)
}

pub(crate) fn build_paid_transfer(ctx: &mut Context<BuildTransferV1>, args: BuildTransferV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildTransferV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;
    let built = paid_transfer(&mut build, &ctx.accounts, args.amount);

    finish(built, build)
}

fn paid_transfer(
    build: &mut Build<'_>,
    accounts: &BuildTransferV1,
    amount: u64,
) -> core::result::Result<(), Stop<Common>> {
    let from = accounts.from.address();
    let paid = CreateAccountWithSeed { base: from, seed: PAID_SEED, space: 0, owner: &crate::ID };
    let views = build.require_accounts(&[paid.address()?])?;

    if is_uninitialized(views.first().ok_or(BuildError::WrongAccounts)?) {
        build.create_account_with_seed_funded_by_payer(&paid)?;
    }

    let metas = [Meta::writable_signer(from), Meta::writable(accounts.to.address())];

    Ok(build.instruction(&System::id(), &metas, &transfer_data(amount))?)
}

pub(crate) fn transfer_data(lamports: u64) -> Vec<u8> {
    [&SYSTEM_TRANSFER.to_le_bytes()[..], &lamports.to_le_bytes()].concat()
}
