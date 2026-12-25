//! Labels that a message prints for an address (`DESIGN.md`, 4.5, "Labels").
//! A label from the signer's own book prints in place of its address. The book holds each label
//! once, and the signer wrote each entry. Any other label prints beside its address.
//! The outer message's names also apply to each nested message, such as a proposal's transaction.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use intents_engine::Chain;
use intents_spec::registry::labels::check_label_for_address;
use intents_spec::Address;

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
    /// The book of the signer who reads the text, by its owner. Only the signer writes it.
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
        let name = self.name_of(address)?;

        let book = matches!(name.source, NameSource::SignersBook { .. });

        Some(match (column, book) {
            (Column::Message, true) => printed_text(&name.label),
            (Column::Message, false) => [base58(address).as_str(), " (", &quoted(&name.label), ")"].concat(),
            (Column::Display, true) => name.label.clone(),
            (Column::Display, false) => format!("{} ({:?})", base58(address), name.label),
        })
    }

    /// The registry reads a book that only it writes, and `add_labels` checked each label with
    /// `check_label_for_address` for the book's owner. So onchain a book label needs no second check.
    /// Offchain a book comes from an RPC or from a sample, and a derived label comes from a template.
    fn name_of(&self, address: &Address) -> Option<&Name> {
        self.names.iter().find(|name| {
            let checked = match name.source {
                NameSource::SignersBook { .. } if cfg!(target_os = "solana") => true,
                NameSource::SignersBook { .. } | NameSource::Implementation | NameSource::OrganizationList => {
                    check_label_for_address(address, &name.label, name.source.book_owner()).is_ok()
                }
            };

            name.address == *address && checked
        })
    }
}
