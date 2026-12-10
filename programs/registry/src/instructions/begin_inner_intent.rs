use anchor_lang::prelude::*;
use sdp_intents_spec::wire::DocumentKind;

use crate::error::RegistryError;
use crate::state::index::IndexAccount;
use crate::state::version::{ImplementationVersion, InterfaceVersion};
use crate::verify::{self, SegmentLayout, UncheckedOutputs};

/// The accounts of `begin_inner_intent`. `verify::check` gives the remaining accounts. The scratch
/// account is the fee payer's PDA or a new account that signs, which `verify::check` tells apart.
#[derive(Accounts)]
pub struct BeginInnerIntent {
    pub fee_payer: Signer,
    pub rent_payer: UncheckedAccount,
    #[account(constraint = interface_index.kind()? == DocumentKind::Interface @ RegistryError::WrongIndexKind)]
    pub interface_index: IndexAccount,
    #[account(
        constraint = implementation_index.kind()? == DocumentKind::Implementation @ RegistryError::WrongIndexKind,
        constraint = implementation_index.header()?.interface == *interface_index.address()
            @ RegistryError::WrongAccount
    )]
    pub implementation_index: IndexAccount,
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
    /// costs one byte when a text prints no label, and a bunker's proposal has few bytes to spare.
    pub labels: Option<&'a [u8]>,
    /// The calling program picks it from its own state, never from the request.
    pub unchecked_outputs: UncheckedOutputs,
}

pub fn begin_inner_intent(ctx: &mut Context<BeginInnerIntent>, args: BeginInnerIntentArgs<'_>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::begin_inner_intent(&ctx.accounts, &passed, args)
}
