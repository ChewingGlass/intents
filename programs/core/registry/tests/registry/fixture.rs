//! An organization in the registry, and the steps that publish its documents.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_registry_client::builder_program_data_address;
use intents_spec::chain::loader::program_data_slot;
use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::{Implementation, Interface};
use registry::state::index::{Index, VersionIndexV2};
use registry::state::tail::tail_offset;

use crate::client::{self, Approval, DeployedBuilder, Publication};
use crate::intents::spec_address;
use crate::svm::{failure, funded, registry_admin, send, units_consumed, Failure, SOL};

/// A transaction holds at most 1,232 bytes, so a buffer takes a document in parts.
const BUFFER_PART: usize = 800;

/// The version account that `publish` wrote, and the compute units that it used.
pub struct MeasuredPublish {
    pub version: Address,
    pub units: u64,
}

/// The `publish` instruction of a document, and the version account that it writes.
pub struct PublishCall {
    pub instruction: anchor_lang::solana_program::instruction::Instruction,
    pub version: Address,
}

/// A compiled document and the name that its index takes.
pub struct Named<'d> {
    pub name: &'d str,
    pub document: &'d [u8],
}

pub struct Organization {
    pub name: String,
    pub address: Address,
    pub authority: Keypair,
}

impl Organization {
    pub fn create(svm: &mut LiteSVM, name: &str) -> Result<Self, Failure> {
        let authority = funded(svm, 10 * SOL)?;
        let admin = registry_admin();
        let create = client::create_organization(&authority.pubkey(), &admin.pubkey(), name, &authority.pubkey());
        send(svm, &[create], &[&authority, &admin])?;

        Ok(Self { name: name.to_owned(), address: client::organization_address(name), authority })
    }

    pub fn index(&self, kind: DocumentKind, name: &str) -> Address {
        client::index_address(kind, &self.address, name)
    }

    /// Writes `document` to a buffer of the organization authority, then publishes it with that key.
    pub fn publish(
        &self,
        svm: &mut LiteSVM,
        name: &str,
        document: &[u8],
        interface_index: Option<Address>,
    ) -> Result<Address, Failure> {
        self.publish_as(svm, &self.authority, name, document, interface_index)
    }

    pub fn publish_as(
        &self,
        svm: &mut LiteSVM,
        authority: &Keypair,
        name: &str,
        document: &[u8],
        interface_index: Option<Address>,
    ) -> Result<Address, Failure> {
        self.publish_measured(svm, authority, name, document, interface_index).map(|published| published.version)
    }

    /// Publishes as [`Self::publish_as`] does, and also returns the compute units of `publish`.
    pub fn publish_measured(
        &self,
        svm: &mut LiteSVM,
        authority: &Keypair,
        name: &str,
        document: &[u8],
        interface_index: Option<Address>,
    ) -> Result<MeasuredPublish, Failure> {
        let call = self.publish_call(svm, authority, name, document, interface_index)?;
        let sent = send(svm, &[call.instruction], &[authority])?;
        let units = units_consumed(&sent.logs, &registry::ID)
            .ok_or_else(|| failure("the logs hold no compute units of the registry".to_owned()))?;

        Ok(MeasuredPublish { version: call.version, units })
    }

    /// Writes `document` to a buffer, and returns the `publish` instruction that reads it.
    pub fn publish_call(
        &self,
        svm: &mut LiteSVM,
        authority: &Keypair,
        name: &str,
        document: &[u8],
        interface_index: Option<Address>,
    ) -> Result<PublishCall, Failure> {
        let target = DocumentTarget::of(document)?;
        let buffer = write_buffer(svm, authority, document)?;
        let index = self.index(target.kind, name);
        let neighbour = |entry: Option<&registry::state::index::VersionEntryV1>| {
            entry.and_then(|entry| {
                let version = bytemuck::cast::<registry::state::wire::SemverV1, SemverV1>(entry.version);

                client::version_address(target.kind, &self.address, name, &version)
            })
        };
        let neighbours = match (target.kind, svm.get_account(&index)) {
            (DocumentKind::Interface, Some(account)) => {
                let stored = registry::state::stored_version(&target.version);
                let index = read_index(&account.data).map_err(|error| failure(error.to_string()))?;

                // `publish` reads the index itself, so it refuses a removed neighbour without its account.
                index
                    .neighbours(&stored)
                    .map_or((None, None), |neighbours| (neighbour(neighbours.lower), neighbour(neighbours.higher)))
            }
            _ => (None, None),
        };
        let publication = Publication {
            payer: authority.pubkey(),
            authority: authority.pubkey(),
            organization: self.address,
            index,
            buffer,
            buffer_writer: authority.pubkey(),
            version: client::version_address(target.kind, &self.address, name, &target.version)
                .ok_or_else(|| failure("an intent has no version account".to_owned()))?,
            interface_index,
            interface_version: Implementation::parse_published(document).ok().and_then(|implementation| {
                client::version_account(DocumentKind::Interface, implementation.implements())
            }),
            lower_version: neighbours.0,
            higher_version: neighbours.1,
        };
        let instruction = client::publish(
            &publication,
            anchor_lang::sha256(document),
            target.published_kind()?,
            name,
            &target.version,
        );

        Ok(PublishCall { instruction, version: publication.version })
    }

    /// Publishes an interface version and makes it the head. `execute` takes only the interface
    /// version that an implementation's range resolves to under the head.
    pub fn publish_head(&self, svm: &mut LiteSVM, name: &str, document: &[u8]) -> Result<Address, Failure> {
        let version = self.publish(svm, name, document, None)?;
        let target = DocumentTarget::of(document)?;
        let change = client::IndexChange {
            authority: self.authority.pubkey(),
            organization: self.address,
            index: self.index(target.kind, name),
        };
        send(svm, &[change.set_head(&target.version)], &[&self.authority])?;

        Ok(version)
    }

    /// Removes an interface version that is not the head. The authority receives its rent.
    pub fn remove_interface(&self, svm: &mut LiteSVM, name: &str, version: &SemverV1) -> Result<(), Failure> {
        let removal = client::Removal {
            authority: self.authority.pubkey(),
            organization: self.address,
            index: self.index(DocumentKind::Interface, name),
            version: client::version_address(DocumentKind::Interface, &self.address, name, version)
                .ok_or_else(|| failure("the version has no account".to_owned()))?,
            recipient: self.authority.pubkey(),
        };

        send(svm, &[client::remove(&removal, version)], &[&self.authority]).map(|_| ())
    }

    /// Publishes the interface and the implementation of the compiled documents under their names, and
    /// approves the implementation's version.
    pub fn publish_approved(
        &self,
        svm: &mut LiteSVM,
        interface: &Named<'_>,
        implementation: &Named<'_>,
    ) -> Result<(), Failure> {
        let interface_index = self.index(DocumentKind::Interface, interface.name);
        self.publish_head(svm, interface.name, interface.document)?;
        let implementation_index = self.index(DocumentKind::Implementation, implementation.name);
        self.publish(svm, implementation.name, implementation.document, Some(interface_index))?;
        let version = DocumentTarget::of(implementation.document)?.version;

        self.approve(svm, &self.approval(&interface_index, &implementation_index), &version)
    }

    /// Approves one version, and adds the implementation to the interface's list when it is missing.
    pub fn approve(&self, svm: &mut LiteSVM, approval: &Approval, version: &SemverV1) -> Result<(), Failure> {
        send(svm, &[approval.approve(&self.authority.pubkey(), version)], &[&self.authority]).map(|_| ())
    }

    /// Pins `version` to the current deployment of `builder`, in a slot after that deployment.
    pub fn pin_builder(
        &self,
        svm: &mut LiteSVM,
        approval: &Approval,
        document: &Address,
        version: &SemverV1,
        builder: &Address,
    ) -> Result<(), Failure> {
        let program_data = builder_program_data_address(&spec_address(builder))
            .map(|address| Address::new_from_array(address.0))
            .map_err(|error| failure(error.to_string()))?;
        let slot = svm
            .get_account(&program_data)
            .and_then(|account| program_data_slot(&account.data))
            .ok_or_else(|| failure("the builder has no deployment slot".to_owned()))?;
        svm.warp_to_slot(slot.saturating_add(1));
        let pin = DeployedBuilder { program: *builder, program_data, slot };

        send(svm, &[approval.set_builder_pin(document, version, &pin)], &[&self.authority]).map(drop)
    }

    pub fn approval(&self, interface_index: &Address, implementation_index: &Address) -> Approval {
        Approval {
            authority: self.authority.pubkey(),
            organization: self.address,
            interface_index: *interface_index,
            implementation_index: *implementation_index,
        }
    }
}

/// The kind and the version that a document states.
pub struct DocumentTarget {
    pub kind: DocumentKind,
    pub version: SemverV1,
}

impl DocumentTarget {
    pub fn published_kind(&self) -> Result<registry::PublishedKind, Failure> {
        registry::PublishedKind::of(self.kind).ok_or_else(|| failure("the registry does not publish an intent".into()))
    }

    pub fn of(document: &[u8]) -> Result<Self, Failure> {
        if let Ok(interface) = Interface::parse_published(document) {
            return Ok(Self { kind: DocumentKind::Interface, version: interface.id().version });
        }

        let implementation = Implementation::parse_published(document).map_err(|error| failure(error.to_string()))?;

        Ok(Self { kind: DocumentKind::Implementation, version: implementation.id().version })
    }
}

/// Writes `document` in parts to a new buffer of `writer`, and returns the buffer's address.
pub fn write_buffer(svm: &mut LiteSVM, writer: &Keypair, document: &[u8]) -> Result<Address, Failure> {
    let buffer_id =
        anchor_lang::sha256(document).first_chunk::<4>().map(|bytes| u32::from_le_bytes(*bytes)).unwrap_or_default();
    let document_len = u16::try_from(document.len()).map_err(|_| failure("the document is too long".into()))?;

    for (part, offset) in document.chunks(BUFFER_PART).zip((0..).step_by(BUFFER_PART)) {
        let offset = u16::try_from(offset).map_err(|_| failure("the offset is too large".into()))?;
        send(svm, &[client::write_buffer(&writer.pubkey(), buffer_id, document_len, offset, part)], &[writer])?;
    }

    Ok(client::buffer_address(&writer.pubkey(), buffer_id))
}

/// An index from the bytes of its account.
pub fn read_index(data: &[u8]) -> anchor_lang::Result<Index<'_>> {
    let header = intents_spec::account_fixed(data).ok_or(registry::RegistryError::WrongAccount)?;

    Index::new(header, data.get(tail_offset::<VersionIndexV2>()..).unwrap_or_default())
}
