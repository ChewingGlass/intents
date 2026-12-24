//! The account of one published version: the fixed part, then the document in its binary form. The
//! registry validated the document at `publish`, and a version account never changes.

use anchor_lang::prelude::*;
use intents_spec::wire::{DocumentIdV1, DocumentKind, PodU16};
use intents_spec::{Circuit, Implementation, Interface};

use crate::error::RegistryError;
use crate::state::spec_address;
use crate::state::tail::{tail_offset, TailAccount};
use crate::state::wire::{PodU64, SemverV1};

#[account]
pub struct InterfaceV1 {
    pub version: SemverV1,
    pub publish_slot: PodU64,
    pub reserved: u8,
}

#[account]
pub struct ImplementationV1 {
    pub version: SemverV1,
    pub publish_slot: PodU64,
    /// The input count of the interface version that the implementation implements. A later minor
    /// declares its added inputs after these.
    pub implements_inputs: u8,
}

#[account]
pub struct CircuitV1 {
    pub version: SemverV1,
    pub publish_slot: PodU64,
    pub reserved: u8,
}

/// The bytes before the document, which every kind shares.
pub const FIXED_LEN: usize = tail_offset::<InterfaceV1>();
const _: () = assert!(FIXED_LEN == intents_spec::VERSION_HEADER_LEN);

const _: () = assert!(core::mem::size_of::<InterfaceV1>() == core::mem::size_of::<ImplementationV1>());
const _: () = assert!(core::mem::size_of::<InterfaceV1>() == core::mem::size_of::<CircuitV1>());

pub type InterfaceVersion = TailAccount<InterfaceV1>;
pub type ImplementationVersion = TailAccount<ImplementationV1>;
pub type CircuitVersion = TailAccount<CircuitV1>;

/// The id that the version account of `kind` at `view` holds. `publish` validated its document.
pub fn held_id(view: &AccountView, kind: DocumentKind) -> Result<DocumentIdV1> {
    let id = match kind {
        DocumentKind::Interface => {
            Interface::parse_published(InterfaceVersion::load(*view)?.as_slice()).map(|interface| *interface.id())
        }
        DocumentKind::Implementation => Implementation::parse_published(ImplementationVersion::load(*view)?.as_slice())
            .map(|implementation| *implementation.id()),
        DocumentKind::Circuit => Circuit::parse(CircuitVersion::load(*view)?.as_slice()).map(|circuit| *circuit.id()),
        DocumentKind::Intent => return Err(RegistryError::WrongIndexKind.into()),
    };

    id.map_err(|_| RegistryError::BadDocument.into())
}

/// The id of `version` of the document that `organization` holds under `name_hash`. The
/// `intents_spec::version_seeds` of this id derive the version account.
pub fn version_id(organization: &Address, name_hash: &[u8; 32], version: &SemverV1) -> DocumentIdV1 {
    let version = intents_spec::wire::SemverV1 {
        major: PodU16::new(version.major.get()),
        minor: PodU16::new(version.minor.get()),
        patch: PodU16::new(version.patch.get()),
    };

    DocumentIdV1 { publisher: spec_address(organization), name_hash: *name_hash, version }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_pinned() {
        assert_eq!(core::mem::size_of::<InterfaceV1>(), 15);
        assert_eq!(core::mem::size_of::<ImplementationV1>(), 15);
        assert_eq!(core::mem::offset_of!(ImplementationV1, implements_inputs), 14);
        assert_eq!(FIXED_LEN, 27);
    }
}
