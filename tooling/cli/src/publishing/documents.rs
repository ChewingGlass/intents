use sha2::{Digest as _, Sha256};

use intents_compiler::{Catalog, CompiledCircuit, CompiledImplementation, CompiledInterface, Id};
use intents_registry_client::{self as registry, IndexView, Publication, VERSION_DOCUMENT_OFFSET};

use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::Address;

use super::{
    implemented_index, implemented_version, place, Document, RegistryIntent, Side, Step, StepSigner, StepTransaction,
    Sync,
};
const BUFFER_PART: usize = 800;
impl Sync<'_> {
    /// `publish` creates a missing index, with the organization authority as its authorities.
    pub(super) fn interface_steps(&self, interface: &CompiledInterface) -> Result<Vec<Step>, String> {
        let document = Document {
            id: &interface.id,
            version: &interface.version,
            bytes: &interface.bytes,
            at: place(DocumentKind::Interface, &interface.id, &interface.version)?,
            interface_index: None,
            interface_version: None,
            kind: DocumentKind::Interface,
        };

        Ok(self.publish_step(&document)?.into_iter().collect())
    }

    pub(super) fn circuit_steps(&self, circuit: &CompiledCircuit) -> Result<Vec<Step>, String> {
        let document = Document {
            id: &circuit.id,
            version: &circuit.version,
            bytes: &circuit.bytes,
            at: place(DocumentKind::Circuit, &circuit.id, &circuit.version)?,
            interface_index: None,
            interface_version: None,
            kind: DocumentKind::Circuit,
        };

        Ok(self.publish_step(&document)?.into_iter().collect())
    }

    pub(super) fn implementation_version_step(
        &self,
        implementation: &CompiledImplementation,
    ) -> Result<Option<Step>, String> {
        let document = Document {
            id: &implementation.id,
            version: &implementation.version,
            bytes: &implementation.bytes,
            at: place(DocumentKind::Implementation, &implementation.id, &implementation.version)?,
            interface_index: Some(implemented_index(implementation)?),
            interface_version: Some(implemented_version(implementation)?),
            kind: DocumentKind::Implementation,
        };

        self.publish_step(&document)
    }

    /// Writes the document to a buffer in parts, then publishes it. A version that the registry
    /// holds must hold the same document, because a version never changes.
    pub(super) fn publish_step(&self, document: &Document<'_>) -> Result<Option<Step>, String> {
        let label = format!("{}@{}", document.id, *document.version);
        let at = &document.at;

        if let Some(account) = self.accounts.get(&at.version) {
            return match account.data.get(VERSION_DOCUMENT_OFFSET..) == Some(document.bytes) {
                true => Ok(None),
                false => Err(format!("the registry holds another document at {label}. Publish a new version.")),
            };
        }

        let bytes = document.bytes;
        let document_hash: [u8; 32] = Sha256::digest(bytes).into();
        let buffer_id = document_hash.first_chunk::<4>().map_or(0, |prefix| u32::from_le_bytes(*prefix));
        let buffer = registry::buffer_address(&self.writer, buffer_id).map_err(|error| error.to_string())?;
        let writes = bytes
            .chunks(BUFFER_PART)
            .zip((0..).step_by(BUFFER_PART))
            .map(|(part, offset)| {
                registry::write_buffer(&self.writer, &buffer, buffer_id, bytes.len(), offset, part)
                    .map(|instruction| StepTransaction {
                        signer: StepSigner::Writer,
                        instructions: vec![instruction],
                        intent: None,
                    })
                    .map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;

        let publication = Publication {
            payer: self.authority,
            authority: self.authority,
            organization: at.organization,
            index: at.index,
            buffer,
            buffer_writer: self.writer,
            version: at.version,
            interface_index: document.interface_index,
            interface_version: document.interface_version,
            lower_version: self.neighbour(document, Side::Lower)?,
            higher_version: self.neighbour(document, Side::Higher)?,
        };

        let inputs = [("buffer", serde_json::Value::from(intents_client::json::base58(&buffer)))];
        let publish = StepTransaction {
            signer: StepSigner::Authority,
            instructions: vec![publication
                .instruction(&document_hash, document.kind, &document.id.name_hash(), document.version)
                .map_err(|error| error.to_string())?],
            intent: Some(RegistryIntent::by_authority("registry.publish", &inputs)),
        };

        let transactions = writes.into_iter().chain([publish]).collect();

        Ok(Some(Step { description: format!("publish {label}"), transactions }))
    }

    /// The version account of the version beside an interface's new version in its major.
    pub(super) fn neighbour(&self, document: &Document<'_>, side: Side) -> Result<Option<Address>, String> {
        if document.kind != DocumentKind::Interface {
            return Ok(None);
        }

        let held = self.index(&document.at.index)?;

        neighbour_version(self.catalog, held.as_ref(), document.id, document.version, side)
            .map(|neighbour| place(DocumentKind::Interface, document.id, &neighbour).map(|at| at.version))
            .transpose()
    }
}

/// The version beside an interface's new version in its major: the highest one below it, or the
/// lowest one above it. The registry holds it, live or removed. A version below it can also come
/// from an earlier step, because the steps publish in order.
pub(super) fn neighbour_version(
    catalog: &Catalog,
    held: Option<&IndexView<'_>>,
    id: &Id,
    version: &SemverV1,
    side: Side,
) -> Option<SemverV1> {
    let held = held.into_iter().flat_map(IndexView::versions);
    let planned = catalog.interface_versions(id).map(|interface| interface.version).filter(|_| side == Side::Lower);
    let same_major =
        held.map(|entry| entry.version).chain(planned).filter(|candidate| candidate.major == version.major);

    match side {
        Side::Lower => same_major.filter(|candidate| candidate < version).max(),
        Side::Higher => same_major.filter(|candidate| candidate > version).min(),
    }
}
