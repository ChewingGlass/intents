//! `chewing.glass/intents.registry.setApprovalPolicy`: the interface's approve authority sets
//! whether a new version of an approved implementation is approved when it is published. The policy
//! applies only to versions published later. The message names the policy that it replaces.

use anchor_lang::prelude::*;
use intents_builder::Build;
use intents_spec::wire::DocumentKind;

use crate::builder::accounts::{
    index_address, organization_address, push_instruction, read_index, update_approvals_accounts,
};
use crate::builder::document_id::DocumentId;
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::text::policy_text;
use crate::state::index::InterfaceIndex;
use crate::{ApprovalPolicyChangeV1, ApprovalUpdate};

pub fn set_policy(
    build: &mut Build<'_>,
    authority: &Address,
    change: &ApprovalPolicyChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let id = DocumentId::unversioned(change.interface)?;
    let organization = organization_address(build, id.organization)?;
    let interface = index_address(build, DocumentKind::Interface, &organization, &id.name_hash())?;
    let views = build.require_accounts(&[interface])?;

    let index: InterfaceIndex = views.first().and_then(read_index).ok_or(Refusal::NoDocument)?;

    build.output_bytes(policy_text(change.approve_new_versions).as_bytes())?;
    build.output_bytes(policy_text(index.approve_new_versions.get()).as_bytes())?;
    let accounts = update_approvals_accounts(index.address(), authority, &organization);
    let update = ApprovalUpdate::SetApprovalPolicy(change.approve_new_versions);

    push_instruction(build, &accounts, &crate::instruction::UpdateApprovals { update })
}
