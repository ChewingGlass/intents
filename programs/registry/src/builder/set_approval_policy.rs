//! `chewing.glass/sdp.registry.setApprovalPolicy`: the interface's approve authority sets whether a new
//! version of an approved implementation is approved when it is published. The policy applies only
//! to versions published later. The message names the policy that it replaces.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::Build;
use sdp_intents_spec::wire::DocumentKind;

use crate::builder::accounts::{index_address, organization_address, push_instruction, IndexAccount};
use crate::builder::document_id::DocumentId;
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::text::policy_text;
use crate::{ApprovalPolicyChangeV1, ApprovalUpdate};

pub fn set_policy(
    build: &mut Build<'_>,
    authority: &Address,
    change: &ApprovalPolicyChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let id = DocumentId::unversioned(change.interface)?;
    let organization = organization_address(build, id.organization)?;
    let interface = index_address(build, DocumentKind::Interface, &organization, &id.name_hash())?;
    let Some(views) = build.require_accounts(&[interface])? else { return Ok(()) };

    let index = views.first().and_then(IndexAccount::read).ok_or(Refusal::NoDocument)?;
    let header = index.index()?.header;

    build.output_bytes(policy_text(change.approve_new_versions).as_bytes())?;
    build.output_bytes(policy_text(header.approve_new_versions.get()).as_bytes())?;
    let accounts = crate::accounts::UpdateApprovals { authority: *authority, organization, index: *index.address() };
    let update = ApprovalUpdate::SetApprovalPolicy(change.approve_new_versions);

    push_instruction(build, &accounts, &crate::instruction::UpdateApprovals { update }.data())
}
