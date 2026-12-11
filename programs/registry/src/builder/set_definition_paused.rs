//! `chewing.glass/sdp.registry.setDefinitionPaused`: the definition pause authority pauses or
//! unpauses one interface or implementation. While a document is paused, `begin_intent` and
//! `begin_inner_intent` refuse every intent that uses it, nested ones too.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::Build;

use crate::builder::accounts::{push_instruction, Located, REGISTRY};
use crate::builder::document_id::DocumentId;
use crate::builder::refusal::Stop;
use crate::builder::text::kind_text;
use crate::state::definition_pause::DEFINITION_PAUSE_SEED;
use crate::DefinitionPausedChangeV1;

pub fn set_paused(
    build: &mut Build<'_>,
    authority: &Address,
    change: &DefinitionPausedChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let id = DocumentId::unversioned(change.document)?;
    let pause = build.program_address(&[DEFINITION_PAUSE_SEED], &REGISTRY)?;
    let Some(located) = Located::find(build, &id)? else { return Ok(()) };

    build.output_bytes(kind_text(located.kind).as_bytes())?;
    let accounts =
        crate::accounts::SetDefinitionPaused { pause, pause_authority: *authority, index: *located.index.address() };

    push_instruction(build, &accounts, &crate::instruction::SetDefinitionPaused { paused: change.paused }.data())
}
