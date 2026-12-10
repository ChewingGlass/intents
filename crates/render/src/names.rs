//! Labels that a message prints for an address (`DESIGN.md`, 4.5, "Labels").
//! A label from the signer's own book prints in place of its address. The book holds each label
//! once, and the signer wrote each entry. Any other label prints beside its address.
//! The outer message's names also apply to each nested message, such as a proposal's transaction.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use sdp_intents_engine::Chain;
use sdp_intents_spec::Address;

use crate::template::{printed_text, quoted};
use crate::{base58, Column, RenderError, Values};

/// A label for an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub address: Address,
    pub label: String,
    pub source: NameSource,
}

/// Where a label comes from, which decides whether it can stand for its address alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameSource {
    /// The book of the signer who reads the text, by its owner. Only the signer writes it, except
    /// for the entry that a bunker's `open` writes for its vault.
    SignersBook { owner: Address },
    /// A name that the implementation derives. A book label can read the same for another address.
    Implementation,
    /// An organization's list, which only a display prints.
    OrganizationList,
}

impl NameSource {
    pub fn book_owner(&self) -> Option<&Address> {
        match self {
            Self::SignersBook { owner } => Some(owner),
            Self::Implementation | Self::OrganizationList => None,
        }
    }
}

impl<C: Chain> Values<'_, '_, C> {
    /// The names of the recipe's implementation, each label rendered with the intent's inputs. The
    /// recipe must be resolved.
    pub fn own_names(&self) -> Result<Vec<Name>, RenderError> {
        let unnamed = Values { names: &[], ..*self };
        let implementation = self.recipe.implementation();

        implementation
            .names()?
            .iter()
            .map(|name| {
                let label = unnamed.render(implementation.name_label(name)?, Column::Message)?;

                Ok(Name { address: self.recipe.name_address(name)?, label, source: NameSource::Implementation })
            })
            .collect()
    }

    /// How the text names `address`, when a name holds it: a label of the signer's book alone, and
    /// any other label beside the address.
    pub(crate) fn named(&self, address: &Address, column: Column) -> Option<String> {
        let name = self.name_of(address, column)?;

        let book = matches!(name.source, NameSource::SignersBook { .. });

        Some(match (column, book) {
            (Column::Message, true) => printed_text(&name.label),
            (Column::Message, false) => format!("{} ({})", base58(address), quoted(&name.label)),
            (Column::LegacyMessage, _) | (Column::BareMessage | Column::Display, true) => name.label.clone(),
            (Column::BareMessage | Column::Display, false) => format!("{} ({:?})", base58(address), name.label),
        })
    }

    fn name_of(&self, address: &Address, column: Column) -> Option<&Name> {
        self.names.iter().find(|name| {
            name.address == *address
                && (column == Column::LegacyMessage
                    || sdp_intents_spec::labels::check_label_for_address(
                        address,
                        &name.label,
                        name.source.book_owner(),
                    )
                    .is_ok())
        })
    }
}
