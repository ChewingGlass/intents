//! `chewing.glass/sdp.registry.setAuthority`: an authority hands its role to another key. The role is
//! `update` or `approve` of a document, or `organization` of an organization, which the document
//! argument then names, such as `chewing.glass`. An index whose new authority is absent follows the
//! organization authority, and the message says so.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::Build;

use crate::builder::accounts::{organization_address, push_instruction, Located, Organization};
use crate::builder::document_id::{organization_name, DocumentId};
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::text::{address_text, authority_text, kind_text};
use crate::{ApprovalUpdate, AuthorityChangeV1, IndexUpdate};

pub fn set_authority(
    build: &mut Build<'_>,
    authority: &Address,
    change: &AuthorityChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    match change.role {
        b"organization" => set_organization_authority(build, authority, change),
        b"update" => set_index_authority(build, authority, change, IndexRole::Update),
        b"approve" => set_index_authority(build, authority, change, IndexRole::Approve),
        _ => Err(Refusal::BadRole.into()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IndexRole {
    Update,
    Approve,
}

fn set_organization_authority(
    build: &mut Build<'_>,
    authority: &Address,
    change: &AuthorityChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let name = organization_name(change.document)?;
    let new_authority = change.new_authority.ok_or(Refusal::NoNewAuthority)?;
    let address = organization_address(build, name.as_bytes())?;
    let Some(views) = build.require_accounts(&[address])? else { return Ok(()) };

    let organization = Organization::read(views.first().ok_or(Refusal::NoOrganization)?)?;

    build.output_bytes(b"organization")?;
    build.output_bytes(address_text(&organization.authority()?).as_bytes())?;
    build.output_bytes(address_text(&new_authority).as_bytes())?;
    let accounts = crate::accounts::SetOrganizationAuthority { organization: address, authority: *authority };

    push_instruction(build, &accounts, &crate::instruction::SetOrganizationAuthority { new_authority }.data())
}

/// The approve role exists only on an interface, and `update_approvals` refuses another kind.
fn set_index_authority(
    build: &mut Build<'_>,
    authority: &Address,
    change: &AuthorityChangeV1<'_>,
    role: IndexRole,
) -> core::result::Result<(), Stop> {
    let id = DocumentId::unversioned(change.document)?;
    let Some(located) = Located::find(build, &id)? else { return Ok(()) };

    let header = located.index.index()?.header;
    let stored = match role {
        IndexRole::Update => header.update_authority,
        IndexRole::Approve => header.approve_authority,
    };

    let new_authority = change.new_authority.unwrap_or_default();
    build.output_bytes(kind_text(located.kind).as_bytes())?;
    build.output_bytes(authority_text(&stored, &located.organization)?.as_bytes())?;
    build.output_bytes(authority_text(&new_authority, &located.organization)?.as_bytes())?;

    let organization = *located.organization.address();
    let index = *located.index.address();

    match role {
        IndexRole::Update => {
            let accounts =
                crate::accounts::UpdateIndex { authority: *authority, organization, index, replacement: None };
            let update = IndexUpdate::SetUpdateAuthority(new_authority);
            push_instruction(build, &accounts, &crate::instruction::UpdateIndex { update }.data())
        }
        IndexRole::Approve => {
            let accounts = crate::accounts::UpdateApprovals { authority: *authority, organization, index };
            let update = ApprovalUpdate::SetApproveAuthority(new_authority);
            push_instruction(build, &accounts, &crate::instruction::UpdateApprovals { update }.data())
        }
    }
}
