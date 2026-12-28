//! A document as `publish` stores it. The builder and the instruction both read it here.

use anchor_lang::prelude::*;
use intents_spec::wire::{DocumentHeaderV1, DocumentIdV1, DocumentKind, DocumentView, NamedPart};
use intents_spec::{Circuit, DocumentName, Fits, Implementation, Interface, PublishError};

use crate::error::RegistryError;
use crate::state::buffer::MAX_DOCUMENT_LEN;
use crate::state::ProgramHasher;

/// A document that passes its kind's checks and the limits of DESIGN.md 4.9. An implementation
/// passes them at [`Unfitted::fit`]. Every message prints the name, and every seed uses its hash,
/// so the name hashes to the id's name hash.
pub(crate) struct Document<'a> {
    pub kind: DocumentKind,
    pub id: &'a DocumentIdV1,
    pub name: DocumentName<'a>,
    pub view: View<'a>,
}

/// What `publish` reads of each kind after [`Document::parse`]. A circuit has no more checks.
#[derive(Clone, Copy)]
pub(crate) enum View<'a> {
    Interface(Interface<'a>),
    Implementation(Unfitted<'a>),
    Circuit,
}

/// An implementation before its checks, which need the interface version that it implements.
#[derive(Clone, Copy)]
pub(crate) struct Unfitted<'a> {
    bytes: &'a [u8],
    implements: &'a DocumentIdV1,
}

impl<'a> Unfitted<'a> {
    pub fn implements(&self) -> &'a DocumentIdV1 {
        self.implements
    }

    /// Runs the checks of the implementation against `interface`, the version that it implements.
    pub fn fit(&self, interface: Interface<'_>) -> Result<Fits<'a>> {
        Implementation::publishable(self.bytes, interface).map_err(|error| {
            match error {
                PublishError::Unprinted(_) => RegistryError::UnprintedInput,
                PublishError::Ambiguity(_) => RegistryError::AmbiguousMessage,
                PublishError::Spec(_) | PublishError::Limit(_) => RegistryError::BadDocument,
            }
            .into()
        })
    }
}

impl<'a> Document<'a> {
    /// The 10,000-byte limit also bounds the seed, segment, and pool tables, which the views do not
    /// expose whole.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        require!(bytes.len() <= MAX_DOCUMENT_LEN, RegistryError::DocumentTooLarge);
        let kind = bytes.get(core::mem::offset_of!(DocumentHeaderV1, kind)).ok_or(RegistryError::BadDocument)?;

        match DocumentKind::try_from(*kind).map_err(|_| RegistryError::BadDocument)? {
            DocumentKind::Interface => {
                let interface = Interface::publishable(bytes).map_err(|_| RegistryError::BadDocument)?;

                Self::named(interface, View::Interface(interface))
            }
            DocumentKind::Implementation => {
                let implementation = Implementation::parse_published(bytes).map_err(|_| RegistryError::BadDocument)?;
                let unfitted = Unfitted { bytes, implements: implementation.implements() };

                Self::named(implementation, View::Implementation(unfitted))
            }
            DocumentKind::Circuit => {
                let circuit = Circuit::parse(bytes).map_err(|_| RegistryError::BadDocument)?;
                circuit.check_limits().map_err(|_| RegistryError::BadDocument)?;

                Self::named(circuit, View::Circuit)
            }
            DocumentKind::Intent | DocumentKind::GuardConfig | DocumentKind::GuardCounter => {
                Err(RegistryError::WrongIndexKind.into())
            }
        }
    }

    fn named<T: NamedPart>(document: DocumentView<'a, T>, view: View<'a>) -> Result<Self> {
        let name = document.bound_name::<ProgramHasher>().map_err(|_| RegistryError::WrongNameHash)?;

        Ok(Self { kind: T::KIND, id: document.id(), name, view })
    }
}
