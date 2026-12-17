use anchor_lang::prelude::*;
use intents_spec::registry::scratch::INTENT_SCRATCH_SEED;

use crate::error::RegistryError;
use crate::intent_args::{AccountCount, BuilderRole, EncodedNestedIntents};
use crate::state::index::{ImplementationIndex, InterfaceIndex};
use crate::state::version::{ImplementationVersion, InterfaceVersion};
use crate::verify::{self, SegmentLayout};

/// `crate::verify` gives the accounts after these and the checks that the documents need.
#[derive(Accounts)]
pub struct BeginIntent {
    pub instructions: Sysvar<SysvarInstructions>,
    #[account(mut)]
    pub fee_payer: Signer,
    /// Address only. The intent names it as the rent payer.
    pub rent_payer: UncheckedAccount,
    #[account(address = implementation_index.header()?.interface @ RegistryError::WrongAccount)]
    pub interface_index: InterfaceIndex,
    pub implementation_index: ImplementationIndex,
    pub interface_version: InterfaceVersion,
    pub implementation_version: ImplementationVersion,
    /// The fee payer's intent scratch account (`state::scratch`), which `begin_intent` creates when
    /// the intent keeps its assertions. Only the PDA is accepted, so the account is never one that
    /// holds a signer's lamports.
    #[account(mut, seeds = [INTENT_SCRATCH_SEED, fee_payer.address().as_ref()], bump)]
    pub scratch: UncheckedAccount,
    pub system_program: Program<System>,
}

impl BeginIntent {
    /// The interface index, the implementation index, the interface version, then the
    /// implementation version.
    pub fn versions(&self) -> [&AccountView; 4] {
        [&self.interface_index, &self.implementation_index, &self.interface_version, &self.implementation_version]
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BeginIntentArgs<'a> {
    /// The intent in its compact binary form (`intents_spec::Intent`).
    pub intent: &'a [u8],
    /// The role of each account of the built instructions, for a program or a remote recipe.
    pub builder_roles: &'a [BuilderRole],
    /// The interface's outputs, each in borsh, in interface order.
    pub outputs: &'a [u8],
    /// The canonical bump of each program address of the implementation, in implementation order, so that each
    /// derives with one hash. The signer's verifier checks offchain that each bump is canonical.
    pub bumps: &'a [u8],
    /// The canonical bumps of a builder's program addresses, which `begin_intent` passes to the
    /// builder as `{builder.bumps}`. The builder refuses any bump that is not canonical.
    pub builder_bumps: &'a [u8],
    pub layout: SegmentLayout,
    pub nested: EncodedNestedIntents<'a>,
    /// The program data accounts that end the accounts, which approve the builder's pin.
    pub builder_program_data: AccountCount,
}

pub fn begin_intent(ctx: &mut Context<BeginIntent>, args: BeginIntentArgs<'_>) -> Result<()> {
    let passed = ctx.remaining_accounts();

    verify::begin_intent(&ctx.accounts, ctx.bumps.scratch, &passed, args)
}
