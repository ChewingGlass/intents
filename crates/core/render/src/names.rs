//! Labels that a message prints for an address (`DESIGN.md`, 4.5, "Labels").
//! A label from the signer's own book prints in place of its address. The book holds each label
//! once, and the signer wrote each entry. Any other label prints beside its address.
//! The principal and its own scope print as the own labels `my vault` and `my scope` when the book
//! holds no label for them. No book entry of another address holds an own label.
//! The outer message's names also apply to each nested message, such as a proposal's transaction.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use intents_engine::Chain;
use intents_spec::registry::labels::{check_label_for_address, imitates_own_label, Labels, OWN_LABEL, OWN_SCOPE_LABEL};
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

/// The labels that a text prints: the signer's own book first, then the own labels, then the
/// derived names in order.
#[derive(Clone, Copy, Default)]
pub struct Names<'r> {
    /// The book of the signer who reads the text. The caller checked that the signer owns it.
    pub book: Option<Labels<'r>>,
    /// The principal of a bundle and its own scope. A text with no principal has none.
    pub own: Option<OwnAccounts>,
    pub derived: &'r [Name],
}

/// The principal and its own scope, which a text prints as `my vault` and `my scope`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnAccounts {
    principal: Address,
    scope: Address,
}

impl OwnAccounts {
    /// `scope` must be the scope at `own_scope_seeds(principal)` under the registry. The registry
    /// passes the own scope that it checked, so it derives no address again.
    pub fn new(principal: Address, scope: Address) -> Self {
        Self { principal, scope }
    }

    /// The accounts of `principal`, with its own scope derived.
    #[cfg(not(target_os = "solana"))]
    pub fn of(principal: Address) -> Option<Self> {
        let seeds = intents_spec::registry::scope::own_scope_seeds(&principal);
        let scope = intents_engine::find_program_address(&seeds, &intents_spec::REGISTRY_PROGRAM)?;

        Some(Self { principal, scope })
    }

    pub fn principal(&self) -> &Address {
        &self.principal
    }

    fn label(&self, address: &Address) -> Option<&'static str> {
        match *address {
            address if address == self.principal => Some(OWN_LABEL),
            address if address == self.scope => Some(OWN_SCOPE_LABEL),
            _ => None,
        }
    }
}

impl<C: Chain> Values<'_, '_, C> {
    /// The names of the recipe's implementation, each label rendered with the intent's inputs. The
    /// recipe must be resolved.
    pub fn own_names(&self) -> Result<Vec<Name>, RenderError> {
        let unnamed = Values { names: Names::default(), ..*self };
        let implementation = self.recipe.implementation();

        implementation
            .names()?
            .iter()
            .map(|name| {
                let label = unnamed.render(implementation.name_label(name)?, Column::Message)?;

                Ok(Name { address: self.recipe.name_address(name)?, label })
            })
            .collect()
    }

    /// How the text names `address`, when a name holds it: a label of the signer's book or an own
    /// label alone, and any other label beside the address.
    pub(crate) fn named(&self, address: &Address, column: Column) -> Option<String> {
        let own_label = || self.names.own.and_then(|own| own.label(address));
        if let Some(label) = self.book_label(address).or_else(own_label) {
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
    /// `check_label_for_address` for the book's owner. A book from before an own label was reserved
    /// can hold one, so onchain an entry that imitates an own label is no label. Offchain a book
    /// comes from an RPC or from a sample, so each label gets the whole check.
    fn book_label(&self, address: &Address) -> Option<&str> {
        let book = self.names.book?;
        let label = book.label_of(address)?;
        let checked = match cfg!(target_os = "solana") {
            true => !imitates_own_label(address, label, &book.header.owner),
            false => check_label_for_address(address, label, Some(&book.header.owner)).is_ok(),
        };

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
