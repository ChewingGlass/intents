//! `build_close_position_v1`: closes an empty position that the owner holds. The program burns the
//! position token and closes the token account, the position mint of a position with token
//! extensions, and the position, with their rent to the owner.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::programs::TOKEN_2022;
use intents_builder::token::NamedMint;
use intents_builder::{Build, BuildError, Meta};

use crate::liquidity::{
    check_holds_position, position_of, position_token_program, CLOSE_POSITION, CLOSE_POSITION_WITH_TOKEN_EXTENSIONS,
};
use crate::position::PositionV1;
use crate::refusal::{finish, Refusal, Stop};
use crate::WHIRLPOOL_PROGRAM;

/// The accounts of `orca.whirlpools.liquidity.close`, in its order.
#[derive(Accounts)]
pub struct BuildClosePositionV1 {
    pub owner: AddressOnly,
    pub position: Loaded<NamedMint>,
    pub position_account: Loaded<Option<PositionV1>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildClosePositionV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildClosePositionV1>, args: BuildClosePositionV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <BuildClosePositionV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;

    finish(build_close(&mut build, &ctx.accounts), build)
}

fn build_close(build: &mut Build<'_>, accounts: &BuildClosePositionV1) -> core::result::Result<(), Stop> {
    let owner = accounts.owner.address();
    let position = accounts.position.address();

    if !position_of(&accounts.position_account, position)?.is_empty() {
        return Err(Refusal::PositionNotEmpty.into());
    }

    let token_program = position_token_program(&accounts.position)?;
    let position_token_account = build.associated_token_address(owner, position, &token_program)?;

    let read_accounts = build.require_accounts(&[position_token_account])?;
    let [position_token] = read_accounts else {
        return Err(BuildError::WrongAccounts.into());
    };

    check_holds_position(position_token, owner, position, &token_program)?;

    let discriminator = match token_program == TOKEN_2022 {
        true => CLOSE_POSITION_WITH_TOKEN_EXTENSIONS,
        false => CLOSE_POSITION,
    };
    let metas = [
        Meta::signer(owner),
        Meta::writable(owner),
        Meta::writable(accounts.position_account.address()),
        Meta::writable(position),
        Meta::writable(&position_token_account),
        Meta::readonly(&token_program),
    ];

    Ok(build.instruction(&WHIRLPOOL_PROGRAM, &metas, &discriminator)?)
}
