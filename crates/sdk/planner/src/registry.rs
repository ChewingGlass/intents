//! The registry's accounts and arguments that the planner derives for each intent.

use intents_engine::{AccountData, Chain, Recipe};
use intents_spec::wire::{DocumentIdV1, DocumentKind};
use intents_spec::{Address, Intent};

use crate::PlanError;

pub use intents_registry_client::REGISTRY_PROGRAM;
pub(crate) use intents_spec::VERSION_HEADER_LEN;

/// The document in a version account, or `None` when the registry does not own the account.
pub(crate) fn version_document<'c>(account: &AccountData<'c>) -> Option<&'c [u8]> {
    account.data.get(VERSION_HEADER_LEN..).filter(|_| *account.owner == REGISTRY_PROGRAM)
}

/// The document in the version account at `address`, which the chain holds.
pub(crate) fn read_version<'c, C: Chain>(chain: &'c C, address: &Address) -> Result<&'c [u8], PlanError> {
    let account = chain.account(address).ok_or(PlanError::Unresolved)?;

    version_document(&account).ok_or(PlanError::NotAVersion(*address))
}

/// An intent's two indexes and two versions.
pub(crate) fn fixed_accounts(recipe: &Recipe<'_>) -> Result<[Address; 4], PlanError> {
    document_accounts(recipe.interface().id(), recipe.implementation().id())
}

/// The two indexes and the two versions of an intent's documents.
pub(crate) fn document_accounts(
    interface: &DocumentIdV1,
    implementation: &DocumentIdV1,
) -> Result<[Address; 4], PlanError> {
    Ok([
        index_address(DocumentKind::Interface, interface)?,
        index_address(DocumentKind::Implementation, implementation)?,
        version_address(DocumentKind::Interface, interface)?,
        version_address(DocumentKind::Implementation, implementation)?,
    ])
}

/// The version accounts of the interface and the implementation that an intent names.
pub(crate) fn intent_versions(intent: &Intent<'_>) -> Result<[Address; 2], PlanError> {
    Ok([
        version_address(DocumentKind::Interface, intent.interface())?,
        version_address(DocumentKind::Implementation, intent.implementation())?,
    ])
}

pub(crate) fn index_address(kind: DocumentKind, id: &DocumentIdV1) -> Result<Address, PlanError> {
    intents_registry_client::index_address(kind, &id.publisher, &id.name_hash).map_err(|_| PlanError::NoRegistryAddress)
}

pub(crate) fn version_address(kind: DocumentKind, id: &DocumentIdV1) -> Result<Address, PlanError> {
    intents_registry_client::version_address(kind, &id.publisher, &id.name_hash, &id.version)
        .map_err(|_| PlanError::NoRegistryAddress)
}
