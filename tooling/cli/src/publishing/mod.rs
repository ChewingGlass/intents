//! The steps that make the registry hold the definitions: create each organization and index,
//! publish each version, set each interface's approvals, set each head, then move each authority. A
//! step is planned only when the registry does not hold its result, so `apply` can run again after a
//! failure.
//!
//! The steps run in an order that the registry accepts. An interface version comes before the
//! implementations of it. An implementation's approval comes before its versions, so that an
//! interface with `approveNewVersions` approves them at publish. Each organization and index is
//! created with the authority that runs `apply`, and the authorities that the files name move last,
//! because each earlier step needs that authority.
//!
//! An approved direct version that calls a builder also gets a pin of the builder's deployment. The
//! registry refuses the version without it. A pin never changes, so a version whose builder was
//! deployed again fails the plan until its next version is published.
//!
//! The catalog holds every version of each id, and the steps publish them lowest first. `publish`
//! checks a new interface version against the live versions beside it in its major, so a step names
//! them from the registry and from the versions that earlier steps publish.
//!
//! The plan first runs the checks of `publish` that the registry's accounts decide, and fails when
//! the registry refuses any publish. So `apply` sends nothing that the registry refuses.

use std::collections::HashMap;

use intents_compiler::{Catalog, CompiledCircuit, CompiledImplementation, CompiledInterface, Id};
use intents_planner::Account;
use intents_registry_client::{self as registry, RegistryInstruction};

use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::Address;

use crate::error::CliError;
use crate::labels::LabelsList;
use crate::lint::publisher;
use crate::retired::RetiredDocument;
use crate::settings::{IndexSettings, OrganizationSettings};
use crate::tree::Kind;

/// One change to the registry, and the transactions that make it, in order.
pub struct Step {
    pub description: String,
    pub transactions: Vec<StepTransaction>,
}

pub struct StepTransaction {
    pub signer: StepSigner,
    pub instructions: Vec<RegistryInstruction>,
    /// The registry intent that builds the same change, which a multisig proposes. `None` for a
    /// change that no registry interface covers.
    pub intent: Option<RegistryIntent>,
}

/// A registry interface by name, such as `registry.publish`, and its inputs other than `signer`,
/// which is the vault of the multisig that proposes it.
pub struct RegistryIntent {
    pub interface: &'static str,
    pub signer: &'static str,
    pub inputs: serde_json::Map<String, serde_json::Value>,
}

impl RegistryIntent {
    /// An intent whose signer input is `authority`, as in most registry interfaces.
    pub fn by_authority(interface: &'static str, inputs: &[(&str, serde_json::Value)]) -> Self {
        let inputs = inputs.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();

        Self { interface, signer: "authority", inputs }
    }
}

/// Which neighbour of a new version a publish names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Lower,
    Higher,
}

/// Who signs a transaction of a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepSigner {
    /// The key that runs `apply`. It writes buffers, and creates organizations unless only another
    /// key, the registry admin, may.
    Writer,
    /// The organization authority, which also pays. With `--squads` it is a vault.
    Authority,
}

/// The definitions, the accounts that the registry holds for them, and the keys that sign. Without
/// `--squads`, the writer and the authority are the same key.
pub struct PublishPlan<'s> {
    pub catalog: &'s Catalog,
    pub organizations: &'s [OrganizationSettings],
    /// The documents that left the tree, which the steps deprecate.
    pub retired: &'s [RetiredDocument],
    pub indexes: &'s [IndexSettings],
    /// The organizations' labels lists, which the registry must hold as the files state them.
    pub lists: &'s [LabelsList],
    pub accounts: &'s HashMap<Address, Account>,
    pub writer: Address,
    pub authority: Address,
    /// The one organization whose documents the steps publish, or every one in the tree.
    pub organization: Option<&'s str>,
}

/// A document's place in the registry.
struct Place {
    organization: Address,
    index: Address,
    version: Address,
}

/// What a document publishes, and where.
struct Document<'d> {
    id: &'d Id,
    version: &'d SemverV1,
    bytes: &'d [u8],
    at: Place,
    interface_index: Option<Address>,
    interface_version: Option<Address>,
    kind: DocumentKind,
}

impl<'d> Document<'d> {
    /// A circuit or an interface. An implementation also names the interface version it implements.
    fn new(kind: DocumentKind, id: &'d Id, version: &'d SemverV1, bytes: &'d [u8]) -> Result<Self, CliError> {
        let at = place(kind, id, version)?;

        Ok(Self { id, version, bytes, at, interface_index: None, interface_version: None, kind })
    }

    fn implementation(implementation: &'d CompiledImplementation) -> Result<Self, CliError> {
        Ok(Self {
            interface_index: Some(implemented_index(implementation)?),
            interface_version: Some(implemented_version(implementation)?),
            ..Self::new(
                DocumentKind::Implementation,
                &implementation.id,
                &implementation.version,
                &implementation.bytes,
            )?
        })
    }
}

/// Every document of the catalog, in the order that the steps publish them: circuits, interfaces,
/// then implementations.
fn documents(catalog: &Catalog) -> Result<Vec<Document<'_>>, CliError> {
    let circuits = sorted_circuits(catalog)
        .into_iter()
        .map(|circuit| Document::new(DocumentKind::Circuit, &circuit.id, &circuit.version, &circuit.bytes));
    let interfaces = sorted_interfaces(catalog)
        .into_iter()
        .map(|interface| Document::new(DocumentKind::Interface, &interface.id, &interface.version, &interface.bytes));
    let implementations = sorted_implementations(catalog).into_iter().map(Document::implementation);

    circuits.chain(interfaces).chain(implementations).collect()
}

mod approvals;
mod builder_pins;
mod documents;
mod indexes;
mod labels;
pub(crate) mod landing;
mod organizations;
mod plan;
pub(crate) mod proposal;
mod refusals;
mod retirements;
mod stale;
#[cfg(test)]
mod tests;

fn all<S: IntoIterator<Item = Step>>(
    results: impl Iterator<Item = Result<S, CliError>>,
) -> Result<Vec<Step>, CliError> {
    results.collect::<Result<Vec<_>, _>>().map(|steps| steps.into_iter().flatten().collect())
}

/// A step of one transaction, which the authority signs, or a multisig proposes as `intent`.
fn intent_step(description: String, instructions: Vec<RegistryInstruction>, intent: RegistryIntent) -> Step {
    let transaction = StepTransaction { signer: StepSigner::Authority, instructions, intent: Some(intent) };

    Step { description, transactions: vec![transaction] }
}

fn organization_names(
    circuits: &[&CompiledCircuit],
    interfaces: &[&CompiledInterface],
    implementations: &[&CompiledImplementation],
) -> Vec<String> {
    let mut names: Vec<String> = circuits
        .iter()
        .map(|circuit| circuit.id.organization.clone())
        .chain(interfaces.iter().map(|interface| interface.id.organization.clone()))
        .chain(implementations.iter().map(|implementation| implementation.id.organization.clone()))
        .collect();
    names.sort_unstable();
    names.dedup();

    names
}

fn document_kind(kind: Kind) -> DocumentKind {
    match kind {
        Kind::Interface => DocumentKind::Interface,
        Kind::Implementation => DocumentKind::Implementation,
        Kind::Circuit => DocumentKind::Circuit,
    }
}

fn place(kind: DocumentKind, id: &Id, version: &SemverV1) -> Result<Place, CliError> {
    let organization = publisher(&id.organization);
    let name_hash = id.name_hash();
    let error = |error: registry::RegistryError| error.to_string();

    Ok(Place {
        organization,
        index: registry::index_address(kind, &organization, &name_hash).map_err(error)?,
        version: registry::version_address(kind, &organization, &name_hash, version).map_err(error)?,
    })
}

fn index_of(kind: DocumentKind, id: &Id) -> Result<Address, CliError> {
    registry::index_address(kind, &publisher(&id.organization), &id.name_hash()).map_err(CliError::from)
}

/// The index of the interface that the implementation implements.
fn implemented_index(implementation: &CompiledImplementation) -> Result<Address, CliError> {
    let implements = &implementation.implements;

    registry::index_address(DocumentKind::Interface, &implements.publisher, &implements.name_hash)
        .map_err(CliError::from)
}

/// The interface version that the implementation's range starts at, which `publish` checks the
/// message against.
fn implemented_version(implementation: &CompiledImplementation) -> Result<Address, CliError> {
    let implements = &implementation.implements;

    registry::version_address(
        DocumentKind::Interface,
        &implements.publisher,
        &implements.name_hash,
        &implements.version,
    )
    .map_err(CliError::from)
}

fn sorted_circuits(catalog: &Catalog) -> Vec<&CompiledCircuit> {
    let mut circuits: Vec<_> = catalog.circuits().collect();
    circuits.sort_by_key(|circuit| (circuit.id.to_string(), circuit.version.to_string()));

    circuits
}

fn sorted_interfaces(catalog: &Catalog) -> Vec<&CompiledInterface> {
    let mut interfaces: Vec<_> = catalog.interfaces().collect();
    interfaces.sort_by_key(|interface| interface.id.to_string());

    interfaces
}

fn sorted_implementations(catalog: &Catalog) -> Vec<&CompiledImplementation> {
    let mut implementations: Vec<_> = catalog.implementations().collect();
    implementations.sort_by_key(|implementation| implementation.id.to_string());

    implementations
}
