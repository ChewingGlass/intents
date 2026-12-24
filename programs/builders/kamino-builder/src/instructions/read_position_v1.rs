//! `read_position_v1`: the owner's shares of a Kamino vault, what they are worth in the vault's
//! asset, and both mints, for the `vault.position` read interface. It builds no instructions.
//! Round 1 reads the vault and asks for its reserves, and round 2 prices the shares as
//! `build_withdraw_v1` does.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::outputs;
use intents_builder::programs::TOKEN;
use intents_builder::token::{associated_token_amount, TokenAccount};
use intents_builder::Build;
use pinocchio::error::ProgramError;

use crate::kamino::address;
use crate::refusal::{finish, Stop};
use crate::vault::{self, Holdings, VaultV1};

/// The accounts of the implementation, in its order. The implementation derives the owner's share
/// account from the share mint that the vault names.
#[derive(Accounts)]
pub struct ReadPositionV1 {
    pub vault: Loaded<VaultV1>,
    pub share_mint: AddressOnly,
    pub owner_share_account: Loaded<Option<TokenAccount<'static>>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadPositionV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadPositionV1>, args: ReadPositionV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(read_position(&mut build, &ctx.accounts), build)
}

outputs! {
    /// The outputs of `vault.position`.
    struct PositionOutputs {
        shares: u64,
        assets: u64,
        share_mint: Address,
        asset: Address,
    }
}

/// An owner with no share account holds no shares.
fn read_position(build: &mut Build<'_>, accounts: &ReadPositionV1) -> core::result::Result<(), Stop> {
    let vault = accounts.vault.read()?;
    let state = &vault.state;
    let shares = associated_token_amount(&accounts.owner_share_account, &address(&state.shares_mint), &TOKEN)?
        .unwrap_or_default()
        .raw();

    let reserves = build.require_accounts(&vault::reserve_addresses(state))?;

    let holdings = Holdings::read(state, reserves)?;
    let assets = holdings.tokens_for(shares).and_then(|tokens| u64::try_from(tokens).ok());
    let assets = assets.ok_or(ProgramError::ArithmeticOverflow)?;

    let outputs =
        PositionOutputs { shares, assets, share_mint: address(&state.shares_mint), asset: address(&state.token_mint) };

    Ok(build.outputs(&outputs)?)
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(PositionOutputs::FIELDS, "chewing.glass/vault.position");
    }
}
