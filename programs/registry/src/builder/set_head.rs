//! `chewing.glass/sdp.registry.setHead`: the update authority makes a published version the head of its
//! document. The message names the head that it replaces.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::Build;

use crate::builder::accounts::{push_instruction, Located};
use crate::builder::document_id::DocumentId;
use crate::builder::refusal::Stop;
use crate::builder::text::{kind_text, version_text};
use crate::builder::version_args;
use crate::{IndexUpdate, VersionChangeV1};

pub fn set_head(
    build: &mut Build<'_>,
    authority: &Address,
    change: &VersionChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let (id, version) = DocumentId::versioned(change.document)?;
    let Some(located) = Located::find(build, &id)? else { return Ok(()) };

    let index = located.index.index()?;
    let previous = match index.header.has_head.get() {
        true => version_text(&index.header.head),
        false => "none".into(),
    };

    build.output_bytes(kind_text(located.kind).as_bytes())?;
    build.output_bytes(previous.as_bytes())?;
    let accounts = crate::accounts::UpdateIndex {
        authority: *authority,
        organization: *located.organization.address(),
        index: *located.index.address(),
        replacement: None,
    };
    let update = IndexUpdate::SetHead(version_args(&version));

    push_instruction(build, &accounts, &crate::instruction::UpdateIndex { update }.data())
}
