//! `chewing.glass/sdp.registry.remove`: the update authority revokes a version. The registry closes the
//! version's account, so the version no longer plans, and keeps its entry, so the version cannot be
//! published again. The rent goes to the authority.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::Build;

use crate::builder::accounts::{push_instruction, version_address, Located};
use crate::builder::document_id::DocumentId;
use crate::builder::refusal::Stop;
use crate::builder::text::kind_text;
use crate::builder::version_args;
use crate::VersionChangeV1;

pub fn remove(
    build: &mut Build<'_>,
    authority: &Address,
    change: &VersionChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let (id, version) = DocumentId::versioned(change.document)?;
    let Some(located) = Located::find(build, &id)? else { return Ok(()) };

    let version_account =
        version_address(build, located.kind, located.organization.address(), &id.name_hash(), &version)?;
    build.output_bytes(kind_text(located.kind).as_bytes())?;
    let accounts = crate::accounts::Remove {
        authority: *authority,
        organization: *located.organization.address(),
        index: *located.index.address(),
        version: version_account,
        recipient: *authority,
    };

    push_instruction(build, &accounts, &crate::instruction::Remove { args: version_args(&version) }.data())
}
