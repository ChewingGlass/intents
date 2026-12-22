//! `chewing.glass/intents.registry.publish`: the update authority publishes the document in a
//! buffer as a new version. A writer fills the buffer first, over several transactions, and the
//! registry checks no authority there, so only the publish is an intent. The builder reads the
//! document from the buffer, so the message names its id and its SHA-256. A change to the buffer
//! after the plan changes the outputs, and `begin_intent` then refuses.
//!
//! When the document has no index, `publish` creates one whose authorities are the organization
//! authority, which must then sign. The head does not move, and the message says which version stays
//! the head.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::state::buffer::{self, BufferV1, MAX_DOCUMENT_LEN};
use crate::state::organization::OrganizationV1;
use crate::state::version::{self as version_account, InterfaceV1};
use crate::state::wire::SemverV1;
use crate::state::{owned_data, stored_version, ProgramHasher};
use crate::PublicationV1;
use anchor_lang::prelude::*;
use anchor_lang::Discriminator;
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};
use intents_spec::wire::{DocumentIdV1, DocumentKind};
use intents_spec::{Circuit, DocumentName, Implementation, Interface};
use pinocchio::account::AccountView;

use crate::builder::accounts::{
    index_address, optional, push_instruction, read_organization, version_address, IndexAccount,
};
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::text::{id_text, kind_text, version_text};

/// `publish` checks the authority, that the version is new, and that an interface version keeps
/// the layout of the versions beside it.
pub fn publish(build: &mut Build<'_>, authority: &Address, change: &PublicationV1) -> core::result::Result<(), Stop> {
    let views = build.require_accounts(&[change.buffer])?;
    let buffer_view = views.first().ok_or(Refusal::NotABuffer)?;
    let buffer_data = owned_data(buffer_view, BufferV1::DISCRIMINATOR).map_err(|_| Refusal::NotABuffer)?;
    let writer = buffer::fixed(&buffer_data).map_err(|_| Refusal::NotABuffer)?.authority;
    let bytes = buffer_data.get(buffer::FIXED_LEN..).ok_or(Refusal::NotABuffer)?;
    let document = Document::parse(bytes)?;

    let target = Target::find(build, &document)?;
    let neighbours = target.neighbour_versions(build, &document)?;

    let document_hash = anchor_lang::sha256(bytes);
    build.output_bytes(kind_text(document.kind).as_bytes())?;
    let id = id_text(
        target.organization.name().ok_or(Refusal::NoOrganization)?,
        document.name.as_str().as_bytes(),
        Some(&document.version()),
    );
    build.output_bytes(id.as_bytes())?;
    build.output_bytes(&document_hash)?;
    build.output_bytes(target.effects(&document)?.as_bytes())?;

    let publication = [
        Meta::rent_payer(),
        Meta::signer(authority),
        Meta::readonly(target.organization.address()),
        Meta::writable(&target.index_address),
        Meta::writable(&change.buffer),
        Meta::writable(&writer),
        Meta::writable(&target.version_address),
        optional(target.interface.as_ref().map(|interface| *interface.index.address()), Meta::readonly),
        optional(target.interface.as_ref().map(|interface| interface.version), Meta::readonly),
        Meta::readonly(&SYSTEM),
        optional(neighbours.lower, Meta::readonly),
        optional(neighbours.higher, Meta::readonly),
    ];

    push_instruction(build, &publication, &crate::instruction::Publish { document_hash })
}

/// The document in a buffer, read in place. Its name is bound to its id's name hash, which the
/// accounts derive from, so the message names the document that the change touches.
struct Document<'a> {
    kind: DocumentKind,
    id: &'a DocumentIdV1,
    name: DocumentName<'a>,
    /// The interface that an implementation names, and the implementation's trust tier.
    implements: Option<(&'a DocumentIdV1, u8)>,
}

impl<'a> Document<'a> {
    fn parse(bytes: &'a [u8]) -> core::result::Result<Self, Stop> {
        if bytes.len() > MAX_DOCUMENT_LEN {
            return Err(Refusal::BadDocument.into());
        }

        let bad = |_| Stop::from(Refusal::BadDocument);

        if let Ok(interface) = Interface::parse_without_hints(bytes) {
            let name = interface.bound_name::<ProgramHasher>().map_err(bad)?;
            return Ok(Self { kind: DocumentKind::Interface, id: interface.id(), name, implements: None });
        }

        if let Ok(implementation) = Implementation::parse_without_hints(bytes) {
            let implements = Some((implementation.implements(), implementation.tier().map_err(bad)?));
            let name = implementation.bound_name::<ProgramHasher>().map_err(bad)?;
            return Ok(Self { kind: DocumentKind::Implementation, id: implementation.id(), name, implements });
        }

        let circuit = Circuit::parse(bytes).map_err(bad)?;
        let name = circuit.bound_name::<ProgramHasher>().map_err(bad)?;

        Ok(Self { kind: DocumentKind::Circuit, id: circuit.id(), name, implements: None })
    }

    fn version(&self) -> SemverV1 {
        stored_version(&self.id.version)
    }

    fn publisher(&self) -> Address {
        Address::new_from_array(self.id.publisher.0)
    }
}

/// The version accounts that `publish` checks a new interface version against.
#[derive(Default)]
struct NeighbourVersions {
    lower: Option<Address>,
    higher: Option<Address>,
}

/// The interface that an implementation implements: its index, the version account that its range
/// starts at, and its id as the message names it.
struct InterfaceTarget<'a> {
    index: IndexAccount<'a>,
    version: Address,
    id: String,
}

/// Where the document goes, and what is there already.
struct Target<'a> {
    organization: Account<OrganizationV1>,
    index_address: Address,
    index: Option<IndexAccount<'a>>,
    version_address: Address,
    interface: Option<InterfaceTarget<'a>>,
}

impl<'a> Target<'a> {
    fn find(build: &mut Build<'a>, document: &Document<'_>) -> core::result::Result<Self, Stop> {
        let publisher = document.publisher();
        let name_hash = document.id.name_hash;
        let document_index = index_address(build, document.kind, &publisher, &name_hash)?;
        let document_version = version_address(build, document.kind, &publisher, &name_hash, &document.version())?;
        let mut wanted = Vec::from([publisher, document_index]);

        // The interface's organization is asked for only when it is another organization, because a
        // builder round names each account once.
        if let Some((implements, _)) = document.implements {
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
        let interface = match (document.implements, rest) {
            (Some((implements, _)), [interface_index, version]) => {
                Some(InterfaceTarget::read(implements, interface_index, version, organization)?)
            }
            (Some((implements, _)), [interface_index, version, interface_organization]) => {
                Some(InterfaceTarget::read(implements, interface_index, version, interface_organization)?)
            }
            _ => None,
        };

        Ok(Self {
            organization: read_organization(organization)?,
            index_address: document_index,
            index: IndexAccount::read(index),
            version_address: document_version,
            interface,
        })
    }

    /// For an interface, the version accounts of the live versions beside the new one in its major.
    fn neighbour_versions(
        &self,
        build: &mut Build<'_>,
        document: &Document<'_>,
    ) -> core::result::Result<NeighbourVersions, Stop> {
        let (DocumentKind::Interface, Some(index)) = (document.kind, &self.index) else {
            return Ok(NeighbourVersions::default());
        };
        let neighbours = index.index()?.neighbours(&document.version());
        let mut address = |entry: &crate::state::index::VersionEntryV1| {
            version_address(
                build,
                DocumentKind::Interface,
                &document.publisher(),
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
    fn effects(&self, document: &Document<'_>) -> core::result::Result<String, Stop> {
        let mut effects = Vec::new();

        if let Some(interface) = &self.interface {
            effects.push(format!("it implements {}", interface.id));
        }

        let head = match &self.index {
            Some(index) => {
                let index = index.index()?;
                index.header.has_head.get().then(|| version_text(&index.header.head))
            }
            None => {
                effects.push("it creates the index, whose authorities are the organization authority".into());
                None
            }
        };

        if let Some((_, tier)) = document.implements {
            effects.push(self.approval_text(tier)?.into());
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
                interface.index.index()?.policy_approves(&self.index_address, &index.index()?, tier)
            }
            _ => false,
        };

        Ok(match approved {
            true => "the interface's approval policy approves it",
            false => "it is not approved until the interface's approve authority approves it",
        })
    }
}

impl<'a> InterfaceTarget<'a> {
    /// The interface index must list the version that the implementation names, as `publish` requires.
    fn read(
        implements: &DocumentIdV1,
        index: &'a AccountView,
        version: &'a AccountView,
        organization: &'a AccountView,
    ) -> core::result::Result<Self, Stop> {
        let index = IndexAccount::read(index).ok_or(Refusal::NoInterfaceVersion)?;
        let lowest = stored_version(&implements.version);
        index.index()?.live_entry(&lowest).map_err(|_| Refusal::NoInterfaceVersion)?;

        let version_data = owned_data(version, InterfaceV1::DISCRIMINATOR).map_err(|_| Refusal::NoInterfaceVersion)?;
        let interface_document = version_account::document(&version_data).map_err(|_| Refusal::NoInterfaceVersion)?;
        let name = Interface::parse_without_hints(interface_document)
            .and_then(|interface| interface.bound_name::<ProgramHasher>());
        let name = name.map_err(|_| Refusal::NoInterfaceVersion)?;
        let organization = read_organization(organization)?;
        let id = format!(
            "{}@^{}",
            id_text(organization.name().ok_or(Refusal::NoOrganization)?, name.as_str().as_bytes(), None),
            version_text(&lowest)
        );

        Ok(Self { index, version: *version.address(), id })
    }
}
