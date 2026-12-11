//! `chewing.glass/sdp.registry.unapprove`: the interface's approve authority withdraws an approval. An id
//! with a version, such as `chewing.glass/bpf.program.upgrade@1.1.0`, withdraws that version's approval. An id
//! without one takes the implementation off the interface's list, so no version stays approved, and
//! the rent of its place in the list goes to the authority.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::Build;

use crate::builder::accounts::push_instruction;
use crate::builder::approve::Approval;
use crate::builder::document_id::DocumentId;
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::text::approved_text;
use crate::builder::version_args;
use crate::ApprovalChangeV1;

pub fn unapprove(
    build: &mut Build<'_>,
    authority: &Address,
    change: &ApprovalChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let implementation_id = DocumentId::parse(change.implementation)?;
    let Some(approval) = Approval::find(build, change.interface, &implementation_id)? else { return Ok(()) };

    let implementation = approval.implementation.index()?;

    let accounts = crate::accounts::Unapprove {
        authority: *authority,
        organization: approval.organization,
        interface_index: *approval.interface.address(),
        implementation_index: *approval.implementation.address(),
        recipient: *authority,
    };

    let Some(version) = implementation_id.version else {
        build.output_bytes(approved_text(&implementation, false, |_, approved| approved).as_bytes())?;

        return push_instruction(build, &accounts, &crate::instruction::Unapprove { version: None }.data());
    };

    let entry = implementation.live_entry(&version).map_err(|_| Refusal::VersionNotLive)?;

    // A set bit is clearable whether or not the list holds the implementation (F10). Clearing a bit
    // that is not set changes nothing, so the build refuses it.
    if !entry.approved.get() {
        return Err(Refusal::NotApproved.into());
    }

    let approved =
        approved_text(&implementation, true, |entry_version, approved| approved && *entry_version != version);
    build.output_bytes(approved.as_bytes())?;
    let data = crate::instruction::Unapprove { version: Some(version_args(&version)) }.data();

    push_instruction(build, &accounts, &data)
}
