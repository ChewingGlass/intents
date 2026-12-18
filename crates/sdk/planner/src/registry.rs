//! The registry's accounts and arguments that the planner derives for each intent.

use intents_engine::{AccountData, Chain, Recipe};
use intents_spec::wire::{DocumentIdV1, DocumentKind};
use intents_spec::{Address, Intent};

use crate::output_intent::{borsh_len, PlannedOutputIntent};
use crate::{Limit, PlanError};

pub use intents_registry_client::REGISTRY_PROGRAM;
pub(crate) use intents_spec::VERSION_HEADER_LEN;
/// `Sysvar1nstructions1111111111111111111111111`.
pub(crate) const INSTRUCTIONS_SYSVAR: Address = Address([
    6, 167, 213, 23, 24, 123, 209, 102, 53, 218, 212, 4, 85, 253, 194, 192, 193, 36, 198, 143, 33, 86, 117, 165, 219,
    186, 203, 95, 8, 0, 0, 0,
]);

/// The registry's `nested` and `builder_program_data` in borsh. `nested` is empty with no
/// output intent and no stated intent. `stated_build` is already a borsh `Vec<u8>`.
pub(crate) fn nested(
    output_intents: &[PlannedOutputIntent],
    stated_build: Option<&[u8]>,
    program_data: usize,
) -> Result<Vec<u8>, PlanError> {
    let output_intent_bytes: Vec<u8> =
        output_intents.iter().flat_map(|output_intent| output_intent.bytes.iter().copied()).collect();
    let stated = match stated_build {
        None => vec![0],
        Some(build) => [&[1][..], build].concat(),
    };
    let program_data = u8::try_from(program_data).map_err(|_| PlanError::DoesNotFit {
        limit: Limit::Accounts,
        used: program_data,
        max: usize::from(u8::MAX),
    })?;

    let nested = match output_intents.is_empty() && stated_build.is_none() {
        true => Vec::new(),
        false => [&borsh_len(output_intents.len())?[..], &output_intent_bytes, &stated].concat(),
    };

    Ok([&borsh_len(nested.len())?[..], &nested, &[program_data]].concat())
}

/// The interface index and the implementation index of the stated intent, whose approval
/// `execute` checks.
pub(crate) fn stated_indexes(recipe: &Recipe<'_>) -> Result<Option<[Address; 2]>, PlanError> {
    let Some(stated) = recipe.stated_intent()? else { return Ok(None) };
    let intent = intents_spec::Intent::parse(stated.document)?;

    Ok(Some([
        index_address(DocumentKind::Interface, intent.interface())?,
        index_address(DocumentKind::Implementation, intent.implementation())?,
    ]))
}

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
    let interface = recipe.interface().id();
    let implementation = recipe.implementation().id();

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_constant_is_the_sysvar() {
        let base58 = |address: &Address| bs58::encode(address.0).into_string();

        assert_eq!(base58(&INSTRUCTIONS_SYSVAR), "Sysvar1nstructions1111111111111111111111111");
    }
}
