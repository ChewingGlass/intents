//! The compact invocation of `Verify` and `BeginFlowStep`, expanded to the data of the registry's
//! `begin_inner_intent`.

use alloc::vec::Vec;

use intents_compact_invocation::{document_id, Invocation, PassedSpan, VersionIds, VERSION_DOCUMENT_OFFSET};
use intents_spec::{Address as SpecAddress, AddressSource, Implementation, RecipeKind};
use solana_address::Address;
use solana_program_error::ProgramError;

use crate::accounts::PassedAccount;
use crate::passthrough::SigningMode;

/// The documents of the interface and implementation versions that the invocation names.
pub struct Documents<'a> {
    pub interface: &'a [u8],
    pub implementation: &'a [u8],
}

pub fn decode(bytes: &[u8], accounts: &[PassedAccount]) -> Result<Invocation, ProgramError> {
    let addresses = accounts.iter().map(|account| SpecAddress(account.address.to_bytes())).collect::<Vec<_>>();

    Invocation::decode(bytes, &addresses).map_err(|_| ProgramError::InvalidInstructionData)
}

pub fn expand(
    invocation: &PassedSpan<'_>,
    documents: &Documents<'_>,
    span: &[u8],
    mode: SigningMode,
    vector_program: &Address,
) -> Result<Vec<u8>, ProgramError> {
    if mode == SigningMode::Vector {
        require_static_vector_programs(documents.implementation, vector_program)?;
    }

    let ids = VersionIds {
        interface: document_id(documents.interface).map_err(|_| ProgramError::InvalidAccountData)?,
        implementation: document_id(documents.implementation).map_err(|_| ProgramError::InvalidAccountData)?,
    };

    invocation
        .expand(ids, &anchor_discriminator(b"global:begin_inner_intent"), span)
        .map_err(|_| ProgramError::InvalidInstructionData)
}

fn require_static_vector_programs(document: &[u8], vector: &Address) -> Result<(), ProgramError> {
    let bad = |_| ProgramError::InvalidAccountData;
    let implementation = Implementation::parse_published(document).map_err(bad)?;
    if implementation.recipe().map_err(bad)? != RecipeKind::Static {
        return Err(ProgramError::InvalidInstructionData);
    }

    let accounts = implementation.accounts().map_err(bad)?;
    let addresses = implementation.implementation_addresses().map_err(bad)?;
    for instruction in implementation.instructions().map_err(bad)? {
        let account = accounts.get(usize::from(instruction.program)).ok_or(ProgramError::InvalidAccountData)?;
        let AddressSource::Static { address, .. } = account.address().map_err(bad)? else {
            return Err(ProgramError::InvalidInstructionData);
        };
        if addresses.get(usize::from(address)).is_none_or(|address| &address.0 != vector.as_array()) {
            return Err(ProgramError::IncorrectProgramId);
        }
    }

    Ok(())
}

/// The document in the data of a registry version account of `kind`, such as
/// `account:InterfaceV1`. The caller checks that the registry owns the account.
pub fn version_document<'a>(data: &'a [u8], kind: &[u8]) -> Result<&'a [u8], ProgramError> {
    if !data.starts_with(&anchor_discriminator(kind)) {
        return Err(ProgramError::InvalidAccountData);
    }

    data.get(VERSION_DOCUMENT_OFFSET..).ok_or(ProgramError::InvalidAccountData)
}

/// The first 8 bytes of the SHA-256 of `name`, as Anchor names an instruction or an account.
fn anchor_discriminator(name: &[u8]) -> [u8; 8] {
    let digest = solana_sha256_hasher::hash(name).to_bytes();
    let [discriminator, ..] = digest.as_chunks::<8>().0 else { return [0; 8] };

    *discriminator
}
