//! `chewing.glass/intents.registry.setAuthority`: an authority hands its role to another key. The
//! role is `update` or `approve` of a document, or `organization` of an organization, which the
//! document argument then names, such as `chewing.glass`. An index whose new authority is absent
//! follows the organization authority, and the message says so.

use anchor_lang::prelude::*;
use intents_builder::{Build, Meta};

use crate::builder::accounts::{
    organization_address, push_instruction, read_organization, update_approvals_accounts, Located,
};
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
    let views = build.require_accounts(&[address])?;

    let organization = read_organization(views.first().ok_or(Refusal::NoOrganization)?)?;

    build.output_bytes(b"organization")?;
    build.output_bytes(address_text(&organization.authority).as_bytes())?;
    build.output_bytes(address_text(&new_authority).as_bytes())?;
    let accounts = [Meta::writable(&address), Meta::signer(authority)];

    push_instruction(build, &accounts, &crate::instruction::SetOrganizationAuthority { new_authority })
}

/// The approve role exists only on an interface, and `update_approvals` refuses another kind.
fn set_index_authority(
    build: &mut Build<'_>,
    authority: &Address,
    change: &AuthorityChangeV1<'_>,
    role: IndexRole,
) -> core::result::Result<(), Stop> {
    let id = DocumentId::unversioned(change.document)?;
    let located = Located::find(build, &id)?;

    let header = &located.index;
    let stored = match role {
        IndexRole::Update => header.update_authority,
        IndexRole::Approve => header.approve_authority,
    };

    let new_authority = change.new_authority.unwrap_or_default();
    build.output_bytes(kind_text(located.kind).as_bytes())?;
    build.output_bytes(authority_text(&stored, &located.organization).as_bytes())?;
    build.output_bytes(authority_text(&new_authority, &located.organization).as_bytes())?;

    match role {
        IndexRole::Update => {
            let accounts = located.update_index(authority, None);
            let update = IndexUpdate::SetUpdateAuthority(new_authority);
            push_instruction(build, &accounts, &crate::instruction::UpdateIndex { update })
        }
        IndexRole::Approve => {
            let accounts =
                update_approvals_accounts(located.index.address(), authority, located.organization.address());
            let update = ApprovalUpdate::SetApproveAuthority(new_authority);
            push_instruction(build, &accounts, &crate::instruction::UpdateApprovals { update })
        }
    }
}
