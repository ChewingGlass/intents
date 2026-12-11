//! `chewing.glass/sdp.registry.setDefinitionPaused`: the definition pause authority pauses or
//! unpauses one interface or implementation. While a document is paused, `begin_intent` and
//! `begin_inner_intent` refuse every intent that uses it, nested ones too.

use anchor_lang::prelude::*;
use anchor_lang::{Discriminator, InstructionData};
use sdp_intents_builder::Build;
use sdp_intents_spec::account_fixed;

use super::build_approve_v1::BuildRegistryChangeV1;
use crate::builder::accounts::{push_instruction, require_authority, Located, REGISTRY};
use crate::builder::document_id::DocumentId;
use crate::builder::refusal::{finish, Refusal, Stop};
use crate::builder::text::kind_text;
use crate::state::definition_pause::{DefinitionPauseV1, DEFINITION_PAUSE_SEED};
use crate::state::owned_data;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildSetDefinitionPausedV1Args<'a> {
    pub document: &'a [u8],
    pub paused: bool,
    pub bumps: &'a [u8],
}

pub fn build_set_definition_paused_v1(
    ctx: &mut Context<BuildRegistryChangeV1>,
    args: BuildSetDefinitionPausedV1Args<'_>,
) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let header_size = <BuildRegistryChangeV1 as TryAccounts>::HEADER_SIZE;
    let mut build = Build::new(ctx.program_id, header_size, &remaining, args.bumps)?;

    finish(set_paused(&mut build, ctx.accounts.authority.address(), &args), build)
}

fn set_paused(
    build: &mut Build<'_>,
    authority: &Address,
    args: &BuildSetDefinitionPausedV1Args<'_>,
) -> core::result::Result<(), Stop> {
    let id = DocumentId::unversioned(args.document)?;
    let pause = build.program_address(&[DEFINITION_PAUSE_SEED], &REGISTRY)?;
    let Some(located) = Located::find(build, &id)? else { return Ok(()) };
    let Some(views) = build.require_accounts(&[pause])? else { return Ok(()) };

    let view = views.first().ok_or(Refusal::NoDefinitionPause)?;
    let data = owned_data(view, DefinitionPauseV1::DISCRIMINATOR).map_err(|_| Refusal::NoDefinitionPause)?;
    let stored: &DefinitionPauseV1 = account_fixed(&data).ok_or(Refusal::NoDefinitionPause)?;
    require_authority(stored.pause_authority == *authority)?;

    build.output_bytes(kind_text(located.kind).as_bytes())?;
    let accounts =
        crate::accounts::SetDefinitionPaused { pause, pause_authority: *authority, index: *located.index.address() };

    push_instruction(build, &accounts, &crate::instruction::SetDefinitionPaused { paused: args.paused }.data())
}
