use alloc::vec::Vec;
use intents_compact_invocation::{document_id, Invocation, PassedSpan, VersionIds, VERSION_DOCUMENT_OFFSET};
use intents_inner_intent::{discriminator, REGISTRY};
use intents_spec::{Address, AddressSource, Implementation, RecipeKind};
use pinocchio::{account::Ref, error::ProgramError, AccountView, Address as Key};

use crate::passthrough::SigningMode;

pub fn decode(bytes: &[u8], accounts: &[AccountView]) -> Result<Invocation, ProgramError> {
    let addresses = accounts.iter().map(|view| Address(view.address().to_bytes())).collect::<Vec<_>>();

    Invocation::decode(bytes, &addresses).map_err(|_| ProgramError::InvalidInstructionData)
}

pub fn expand(
    invocation: &PassedSpan<'_>,
    accounts: &[AccountView],
    span: &[u8],
    mode: SigningMode,
    vector_program: &Key,
) -> Result<Vec<u8>, ProgramError> {
    let [_, _, _, _, interface, implementation, ..] = accounts else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let interface = document(interface, b"account:InterfaceV1")?;
    let implementation = document(implementation, b"account:ImplementationV1")?;
    if mode == SigningMode::Vector {
        require_static_vector_programs(&implementation, vector_program)?;
    }

    let ids = VersionIds {
        interface: document_id(&interface).map_err(|_| ProgramError::InvalidAccountData)?,
        implementation: document_id(&implementation).map_err(|_| ProgramError::InvalidAccountData)?,
    };

    invocation
        .expand(ids, &discriminator(b"global:begin_inner_intent"), span)
        .map_err(|_| ProgramError::InvalidInstructionData)
}

fn require_static_vector_programs(document: &[u8], vector: &Key) -> Result<(), ProgramError> {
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

fn document<'a>(view: &'a AccountView, kind: &[u8]) -> Result<Ref<'a, [u8]>, ProgramError> {
    if !view.owned_by(&REGISTRY) {
        return Err(ProgramError::InvalidAccountOwner);
    }

    let bytes = view.try_borrow()?;
    let discriminator = discriminator(kind);

    if !bytes.starts_with(&discriminator) {
        return Err(ProgramError::InvalidAccountData);
    }

    Ref::try_map(bytes, |bytes| bytes.get(VERSION_DOCUMENT_OFFSET..).ok_or(()))
        .map_err(|_| ProgramError::InvalidAccountData)
}
