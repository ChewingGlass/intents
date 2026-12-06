use anchor_lang::prelude::*;
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::SNAPSHOT_SEED;

use crate::error::RegistryError;
use crate::state::index::IndexAccount;
use crate::state::version::{ImplementationVersion, InterfaceVersion};
use crate::verify::{self, SegmentLayout};

/// `crate::verify` gives the accounts after these and the checks that the documents need.
#[derive(Accounts)]
pub struct VerifyIntent {
    pub instructions: Sysvar<SysvarInstructions>,
    /// The role check lets the fee payer be a writable signer. Only a writable signer can be the
    /// fee payer, so any other account fails.
    #[account(constraint = fee_payer.is_signer() && fee_payer.is_writable() @ RegistryError::FeePayerNotSigner)]
    pub fee_payer: UncheckedAccount,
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
    /// The fee payer's guard snapshot (`state::snapshot`), which `verify_intent` creates when the
    /// intent keeps its assertions. Only the PDA is accepted, so the snapshot is never an account
    /// that holds a signer's lamports.
    #[account(mut, seeds = [SNAPSHOT_SEED, fee_payer.address().as_ref()], bump)]
    pub snapshot: UncheckedAccount,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct VerifyArgs<'a> {
    pub intent: &'a [u8],
    pub builder_roles: &'a [u8],
    /// The interface's outputs, in borsh.
    pub outputs: &'a [u8],
    /// The canonical bump of each program address of the implementation, in implementation order, so that each
    /// derives with one hash. The signer's verifier checks offchain that each bump is canonical.
    pub bumps: &'a [u8],
    /// The canonical bumps of a builder's program addresses, which `verify_intent` passes to the
    /// builder as `{builder.bumps}`. The builder refuses any bump that is not canonical.
    pub builder_bumps: &'a [u8],
    pub layout: SegmentLayout,
    /// A flow step's position, then the flow's intent, or empty. When it is set, the flow's
    /// implementation version is the last account, and `verify_intent` checks that the segment is
    /// that step of that flow.
    pub flow: &'a [u8],
    /// The witness of each intent output (`verify::nested`).
    pub nested: &'a [u8],
}

pub fn verify_intent(ctx: &mut Context<VerifyIntent>, args: VerifyArgs<'_>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::verify_intent(&ctx.accounts, ctx.bumps.snapshot, &passed, args)
}
