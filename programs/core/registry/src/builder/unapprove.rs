//! `chewing.glass/intents.registry.unapprove`: the interface's approve authority withdraws an
//! approval. An id with a version, such as `chewing.glass/bpf.program.upgrade@1.1.0`, withdraws
//! that version's approval. An id without one takes the implementation off the interface's list, so
//! no version stays approved, and the rent of its place in the list goes to the authority.

use anchor_lang::prelude::*;
use intents_builder::{Build, Meta};

use crate::builder::accounts::index_lists;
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
    let approval = Approval::find(build, change.interface, &implementation_id)?;

    let implementation = index_lists(&approval.implementation)?;

    let Some(version) = implementation_id.version else {
        build.output_bytes(approved_text(&implementation, false, |_, approved| approved).as_bytes())?;
        let accounts = [
            Meta::signer(authority),
            Meta::readonly(&approval.organization),
            Meta::writable(approval.interface.address()),
            Meta::readonly(approval.implementation.address()),
            Meta::writable(authority),
        ];

        return push_instruction(build, &accounts, &crate::instruction::Unlist {});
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
    let accounts = [
        Meta::signer(authority),
        Meta::readonly(&approval.organization),
        Meta::readonly(approval.interface.address()),
        Meta::writable(approval.implementation.address()),
    ];

    let instruction = crate::instruction::UnapproveVersion { args: version_args(&version) };

    push_instruction(build, &accounts, &instruction)
}
