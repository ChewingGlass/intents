//! Labels that a message prints for an address (`DESIGN.md`, 4.5, "Labels").
//! A label from the signer's own book prints in place of its address. The book holds each label
//! once, and the signer wrote each entry. Any other label prints beside its address.
//! The outer message's names also apply to each nested message, such as a proposal's transaction.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use intents_engine::Chain;
use intents_spec::registry::labels::{check_label_for_address, Labels};
use intents_spec::Address;

use crate::template::{printed_text, quoted};
use crate::{base58, Column, RenderError, Values};

/// A label that an implementation or an organization's list gives an address. It prints beside the
/// address, because a book label can read the same for another address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub address: Address,
    pub label: String,
}

/// The labels that a text prints: the signer's own book first, then the derived names in order.
#[derive(Clone, Copy, Default)]
pub struct Names<'r> {
    /// The book of the signer who reads the text. The caller checked that the signer owns it.
    pub book: Option<Labels<'r>>,
    pub derived: &'r [Name],
}

impl<C: Chain> Values<'_, '_, C> {
    /// The names of the recipe's implementation, each label rendered with the intent's inputs. The
    /// recipe must be resolved. A label renders in the display column, so a string input prints
    /// without quotes, and [`Self::named`] quotes the label once in a message.
    pub fn own_names(&self) -> Result<Vec<Name>, RenderError> {
        let unnamed = Values { names: Names::default(), ..*self };
        let implementation = self.recipe.implementation();

        implementation
            .names()?
            .iter()
            .map(|name| {
                let label = unnamed.render(implementation.name_label(name)?, Column::Display)?;

                Ok(Name { address: self.recipe.name_address(name)?, label })
            })
            .collect()
    }

    /// How the text names `address`, when a name holds it: a label of the signer's book alone, and
    /// any other label beside the address.
    pub(crate) fn named(&self, address: &Address, column: Column) -> Option<String> {
        if let Some(label) = self.book_label(address) {
            return Some(match column {
                Column::Message => printed_text(label),
                Column::Display => label.to_owned(),
            });
        }

        let name = self.derived_name(address)?;

        Some(match column {
            Column::Message => [base58(address).as_str(), " (", &quoted(&name.label), ")"].concat(),
            Column::Display => format!("{} ({:?})", base58(address), name.label),
        })
    }

    /// The registry reads a book that only it writes, and `add_labels` checked each label with
    /// `check_label_for_address` for the book's owner. So onchain a book label needs no second check.
    /// Offchain a book comes from an RPC or from a sample.
    fn book_label(&self, address: &Address) -> Option<&str> {
        let book = self.names.book?;
        let label = book.label_of(address)?;
        let checked =
            cfg!(target_os = "solana") || check_label_for_address(address, label, Some(&book.header.owner)).is_ok();

        checked.then_some(label)
    }

    /// A derived label comes from a template, so it is checked as a label of no book.
    fn derived_name(&self, address: &Address) -> Option<&Name> {
        self.names
            .derived
            .iter()
            .find(|name| name.address == *address && check_label_for_address(address, &name.label, None).is_ok())
    }
}
