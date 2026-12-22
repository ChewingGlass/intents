//! `chewing.glass/intents.registry.approve`: the interface's approve authority approves one version
//! of an implementation. A version is approved when the interface lists the implementation and the
//! version's entry is approved. `approve` adds the implementation to the list when it is missing,
//! and clears the approvals of its other versions first. The message names every version that is
//! approved after the change.

use anchor_lang::prelude::*;
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};
use intents_spec::wire::DocumentKind;

use crate::builder::accounts::{index_address, index_lists, organization_address, push_instruction, read_index};
use crate::builder::document_id::{DocumentId, VersionedId};
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::text::{approved_text, later_versions_text};
use crate::builder::version_args;
use crate::state::index::{ImplementationIndex, InterfaceIndex};
use crate::ApprovalChangeV1;

pub fn approve(
    build: &mut Build<'_>,
    authority: &Address,
    change: &ApprovalChangeV1<'_>,
) -> core::result::Result<(), Stop> {
    let VersionedId { id: implementation_id, version } = DocumentId::versioned(change.implementation)?;
    let approval = Approval::find(build, change.interface, &implementation_id)?;

    let implementation = index_lists(&approval.implementation)?;
    let listed = approval.listed()?;

    let approved = approved_text(&implementation, true, |entry_version, approved| {
        (listed && approved) || *entry_version == version
    });
    build.output_bytes(approved.as_bytes())?;
    build.output_bytes(later_versions_text(approval.interface.approve_new_versions.get()).as_bytes())?;

    let accounts = [
        Meta::rent_payer(),
        Meta::signer(authority),
        Meta::readonly(&approval.organization),
        Meta::writable(approval.interface.address()),
        Meta::writable(approval.implementation.address()),
        Meta::readonly(&SYSTEM),
    ];

    push_instruction(build, &accounts, &crate::instruction::Approve { args: version_args(&version) })
}

/// The interface's organization, which resolves its approve authority, and the two indexes.
pub(crate) struct Approval {
    pub organization: Address,
    pub interface: InterfaceIndex,
    pub implementation: ImplementationIndex,
}

impl Approval {
    pub fn find(
        build: &mut Build<'_>,
        interface: &[u8],
        implementation: &DocumentId<'_>,
    ) -> core::result::Result<Self, Stop> {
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

        let views = build.require_accounts(&[interface_index, implementation_index])?;
        let [interface, implementation] = views else { return Err(Refusal::NoDocument.into()) };
        let interface = read_index(interface).ok_or(Refusal::NoDocument)?;
        let implementation = read_index(implementation).ok_or(Refusal::NoDocument)?;

        Ok(Self { organization, interface, implementation })
    }

    /// The interface lists the implementation.
    pub fn listed(&self) -> core::result::Result<bool, Stop> {
        Ok(index_lists(&self.interface)?.approves(self.implementation.address()))
    }
}
