//! `chewing.glass/intents.registry.publish`: the update authority publishes the document in a
//! buffer as a new version. A writer fills the buffer first, over several transactions, and the
//! registry checks no authority there, so only the publish is an intent. The builder reads the
//! document from the buffer, so the message names its id and its SHA-256. A change to the buffer
//! after the plan changes the outputs, and `execute` then refuses.
//!
//! When the document has no index, `publish` creates one whose authorities are the organization
//! authority, which must then sign. The head does not move, and the message says which version stays
//! the head.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::document::{Document, Unfitted, View};
use crate::state::buffer::BufferAccount;
use crate::state::index::{IndexAccount, InterfaceIndex};
use crate::state::organization::OrganizationV1;
use crate::state::version::InterfaceVersion;
use crate::state::{stored_version, ProgramHasher};
use crate::{PublicationV1, PublishArgs, PublishedKind};
use anchor_lang::prelude::*;
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};
use intents_spec::wire::DocumentKind;
use intents_spec::Interface;
use pinocchio::account::AccountView;

use crate::builder::accounts::{
    index_address, index_lists, optional, push_instruction, read_index, read_organization, version_address,
};
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::text::{id_text, kind_text, version_text};

/// `publish` checks the authority, that the version is new, and that an interface version keeps
/// the layout of the versions beside it.
pub fn publish(build: &mut Build<'_>, authority: &Address, change: &PublicationV1) -> core::result::Result<(), Stop> {
    let views = build.require_accounts(&[change.buffer])?;
    let buffer = BufferAccount::load(*views.first().ok_or(Refusal::NotABuffer)?).map_err(|_| Refusal::NotABuffer)?;
    let bytes = buffer.as_slice();
    let document = Document::parse(bytes).map_err(|_| Refusal::BadDocument)?;

    let target = Target::find(build, &document)?;
    let neighbours = target.neighbour_versions(build, &document)?;

    let document_hash = anchor_lang::sha256(bytes);
    build.output_bytes(kind_text(document.kind).as_bytes())?;
    let id = id_text(
        target.organization.name().ok_or(Refusal::NoOrganization)?,
        document.name.as_str().as_bytes(),
        Some(&stored_version(&document.id.version)),
    );
    build.output_bytes(id.as_bytes())?;
    build.output_bytes(&document_hash)?;
    build.output_bytes(target.effects()?.as_bytes())?;

    let publication = [
        Meta::rent_payer(),
        Meta::signer(authority),
        Meta::readonly(target.organization.address()),
        Meta::writable(&target.index_address),
        Meta::writable(&change.buffer),
        Meta::writable(&buffer.authority),
        Meta::writable(&target.version_address),
        optional(target.interface.as_ref().map(|interface| *interface.index.address()), Meta::readonly),
        optional(target.interface.as_ref().map(|interface| interface.version), Meta::readonly),
        Meta::readonly(&SYSTEM),
        optional(neighbours.lower, Meta::readonly),
        optional(neighbours.higher, Meta::readonly),
    ];

    let kind = PublishedKind::of(document.kind).ok_or(Refusal::BadDocument)?;
    let args = PublishArgs::new(document_hash, kind, document.id);

    push_instruction(build, &publication, &crate::instruction::Publish { args })
}

/// The version accounts that `publish` checks a new interface version against.
#[derive(Default)]
struct NeighbourVersions {
    lower: Option<Address>,
    higher: Option<Address>,
}

/// The interface that an implementation implements: its index, the version account that its range
/// starts at, and its id as the message names it. `tier` is the implementation's.
struct InterfaceTarget {
    index: InterfaceIndex,
    version: Address,
    id: String,
    tier: u8,
}

/// Where the document goes, and what is there already.
struct Target {
    organization: Account<OrganizationV1>,
    index_address: Address,
    index: Option<IndexAccount>,
    version_address: Address,
    interface: Option<InterfaceTarget>,
}

impl Target {
    fn find(build: &mut Build<'_>, document: &Document<'_>) -> core::result::Result<Self, Stop> {
        let publisher = Address::new_from_array(document.id.publisher.0);
        let name_hash = document.id.name_hash;
        let document_index = index_address(build, document.kind, &publisher, &name_hash)?;
        let document_version =
            version_address(build, document.kind, &publisher, &name_hash, &stored_version(&document.id.version))?;
        let mut wanted = Vec::from([publisher, document_index]);

        // The interface's organization is asked for only when it is another organization, because a
        // builder round names each account once.
        if let View::Implementation(implementation) = document.view {
            let implements = implementation.implements();
            let organization = Address::new_from_array(implements.publisher.0);
            let lowest = stored_version(&implements.version);
            wanted.push(index_address(build, DocumentKind::Interface, &organization, &implements.name_hash)?);
            wanted.push(version_address(
                build,
                DocumentKind::Interface,
                &organization,
                &implements.name_hash,
                &lowest,
            )?);
            wanted.extend((organization != publisher).then_some(organization));
        }

        let views = build.require_accounts(&wanted)?;
        let [organization, index, rest @ ..] = views else { return Err(Refusal::NoOrganization.into()) };
        let interface = match (document.view, rest) {
            (View::Implementation(implementation), [interface_index, version, other_organization @ ..]) => {
                let organization = other_organization.first().unwrap_or(organization);

                Some(InterfaceTarget::read(implementation, interface_index, version, organization)?)
            }
            _ => None,
        };

        Ok(Self {
            organization: read_organization(organization)?,
            index_address: document_index,
            index: read_index(index),
            version_address: document_version,
            interface,
        })
    }

    /// For an interface, the version accounts of the versions beside the new one in its major.
    fn neighbour_versions(
        &self,
        build: &mut Build<'_>,
        document: &Document<'_>,
    ) -> core::result::Result<NeighbourVersions, Stop> {
        let (DocumentKind::Interface, Some(index)) = (document.kind, &self.index) else {
            return Ok(NeighbourVersions::default());
        };
        let neighbours = index_lists(index)?
            .neighbours(&stored_version(&document.id.version))
            .map_err(|_| Refusal::RemovedNeighbour)?;
        let mut address = |entry: &crate::state::index::VersionEntryV1| {
            version_address(
                build,
                DocumentKind::Interface,
                self.organization.address(),
                &document.id.name_hash,
                &entry.version,
            )
        };

        Ok(NeighbourVersions {
            lower: neighbours.lower.map(&mut address).transpose()?,
            higher: neighbours.higher.map(&mut address).transpose()?,
        })
    }

    /// What the publish does besides adding the version, in words.
    fn effects(&self) -> core::result::Result<String, Stop> {
        let mut effects = Vec::new();

        if let Some(interface) = &self.interface {
            effects.push(format!("it implements {}", interface.id));
        }

        let head = match &self.index {
            Some(index) => index.has_head.get().then(|| version_text(&index.head)),
            None => {
                effects.push("it creates the index, whose authorities are the organization authority".into());
                None
            }
        };

        if let Some(interface) = &self.interface {
            effects.push(self.approval_text(interface.tier)?.into());
        }

        effects.push(match head {
            Some(head) => format!("the head stays {head}"),
            None => "no version is the head".into(),
        });

        Ok(effects.join("; "))
    }

    /// Whether the interface's policy approves the new version (`Index::policy_approves`), as
    /// `publish` decides it.
    fn approval_text(&self, tier: u8) -> core::result::Result<&'static str, Stop> {
        let approved = match (&self.interface, &self.index) {
            (Some(interface), Some(index)) => {
                index_lists(&interface.index)?.policy_approves(&self.index_address, &index_lists(index)?, tier)
            }
            _ => false,
        };

        Ok(match approved {
            true => "the interface's approval policy approves it",
            false => "it is not approved until the interface's approve authority approves it",
        })
    }
}

impl InterfaceTarget {
    /// The interface index must list the version that the implementation names, and the
    /// implementation must fit it, as `publish` requires.
    fn read(
        implementation: Unfitted<'_>,
        index: &AccountView,
        version: &AccountView,
        organization: &AccountView,
    ) -> core::result::Result<Self, Stop> {
        let index = read_index(index).ok_or(Refusal::NoInterfaceVersion)?;
        let lowest = stored_version(&implementation.implements().version);
        index_lists(&index)?.live_entry(&lowest).map_err(|_| Refusal::NoInterfaceVersion)?;

        let interface_version = InterfaceVersion::load(*version).map_err(|_| Refusal::NoInterfaceVersion)?;
        let interface =
            Interface::parse_without_hints(interface_version.as_slice()).map_err(|_| Refusal::NoInterfaceVersion)?;
        let name = interface.bound_name::<ProgramHasher>().map_err(|_| Refusal::NoInterfaceVersion)?;
        let fits = implementation.fit(interface).map_err(|_| Refusal::BadDocument)?;
        let tier = fits.implementation().tier().map_err(|_| Refusal::BadDocument)?.code();
        let organization = read_organization(organization)?;
        let id = format!(
            "{}@^{}",
            id_text(organization.name().ok_or(Refusal::NoOrganization)?, name.as_str().as_bytes(), None),
            version_text(&lowest)
        );

        Ok(Self { index, version: *version.address(), id, tier })
    }
}
