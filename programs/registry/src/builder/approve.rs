//! `chewing.glass/sdp.registry.approve`: the interface's approve authority approves one version of an
//! implementation. A version is approved when the interface lists the implementation and the
//! version's entry is approved. `approve` adds the implementation to the list when it is missing,
//! and clears the approvals of its other versions first. The message names every version that is
//! approved after the change.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::programs::SYSTEM;
use sdp_intents_builder::{Build, RENT_PAYER};
use sdp_intents_spec::wire::DocumentKind;

use crate::builder::accounts::{index_address, organization_address, push_instruction, IndexAccount};
use crate::builder::document_id::DocumentId;
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::text::{approved_text, later_versions_text};
use crate::builder::version_args;
use crate::ApprovalChangeV1;

pub fn approve(
    build: &mut Build<'_>,
    authority: &Address,
    change: &ApprovalChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let (implementation_id, version) = DocumentId::versioned(change.implementation)?;
    let Some(approval) = Approval::find(build, change.interface, &implementation_id)? else { return Ok(()) };

    let implementation = approval.implementation.index()?;
    let listed = approval.listed()?;

    let approved = approved_text(&implementation, true, |entry_version, approved| {
        (listed && approved) || *entry_version == version
    });
    build.output_bytes(approved.as_bytes())?;
    build
        .output_bytes(later_versions_text(approval.interface.index()?.header.approve_new_versions.get()).as_bytes())?;

    let accounts = crate::accounts::Approve {
        payer: RENT_PAYER,
        authority: *authority,
        organization: approval.organization,
        interface_index: *approval.interface.address(),
        implementation_index: *approval.implementation.address(),
        system_program: SYSTEM,
    };

    push_instruction(build, &accounts, &crate::instruction::Approve { args: version_args(&version) }.data())
}

/// The interface's organization, which resolves its approve authority, and the two indexes.
pub(crate) struct Approval<'a> {
    pub organization: Address,
    pub interface: IndexAccount<'a>,
    pub implementation: IndexAccount<'a>,
}

impl<'a> Approval<'a> {
    /// `None` when the round asks for the accounts.
    pub fn find(
        build: &mut Build<'a>,
        interface: &[u8],
        implementation: &DocumentId<'_>,
    ) -> core::result::Result<Option<Self>, Stop> {
        let interface_id = DocumentId::unversioned(interface)?;
        let organization = organization_address(build, interface_id.organization)?;
        let interface_index = index_address(build, DocumentKind::Interface, &organization, &interface_id.name_hash())?;
        let implementation_organization = organization_address(build, implementation.organization)?;
        let implementation_index = index_address(
            build,
            DocumentKind::Implementation,
            &implementation_organization,
            &implementation.name_hash(),
        )?;

        let Some(views) = build.require_accounts(&[interface_index, implementation_index])? else {
            return Ok(None);
        };
        let [interface, implementation] = views else { return Err(Refusal::NoDocument.into()) };
        let interface = IndexAccount::read(interface).ok_or(Refusal::NoDocument)?;
        let implementation = IndexAccount::read(implementation).ok_or(Refusal::NoDocument)?;

        Ok(Some(Self { organization, interface, implementation }))
    }

    /// The interface lists the implementation.
    pub fn listed(&self) -> core::result::Result<bool, Stop> {
        Ok(self.interface.index()?.approves(self.implementation.address()))
    }
}
