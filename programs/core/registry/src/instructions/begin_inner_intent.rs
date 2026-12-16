use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::index::{ImplementationIndex, InterfaceIndex};
use crate::state::version::{ImplementationVersion, InterfaceVersion};
use crate::verify::{self, SegmentLayout, UncheckedOutputs};

/// The accounts of `begin_inner_intent`. `verify::check` gives the remaining accounts. The scratch
/// account is the fee payer's PDA or a new account that signs, which `verify::check` tells apart.
#[derive(Accounts)]
pub struct BeginInnerIntent {
    #[account(mut)]
    pub fee_payer: Signer,
    /// Address only. The intent names it as the rent payer.
    pub rent_payer: UncheckedAccount,
    #[account(address = implementation_index.header()?.interface @ RegistryError::WrongAccount)]
    pub interface_index: InterfaceIndex,
    pub implementation_index: ImplementationIndex,
    pub interface_version: InterfaceVersion,
    pub implementation_version: ImplementationVersion,
    #[account(mut)]
    pub scratch: UncheckedAccount,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BeginInnerIntentArgs<'a> {
    pub intent: &'a [u8],
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    pub layout: SegmentLayout,
    pub chain_len: u8,
    pub instructions: &'a [u8],
    /// The witness of each intent output (`verify::nested`), whose accounts end the accounts.
    pub nested: &'a [u8],
    /// The signer's book, then the index of each entry that the text prints as a `u16`. An option
    /// costs one byte when a text prints no label, and a v1 transaction has few bytes to spare.
    pub labels: Option<&'a [u8]>,
    /// The calling program picks it from its own state, never from the request.
    pub unchecked_outputs: UncheckedOutputs,
}

pub fn begin_inner_intent(ctx: &mut Context<BeginInnerIntent>, args: BeginInnerIntentArgs<'_>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::begin_inner_intent(&ctx.accounts, &passed, args)
}
