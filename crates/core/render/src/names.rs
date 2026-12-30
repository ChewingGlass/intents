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
use intents_spec::registry::scope::{ScopeHeader, ScopeKind};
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
    /// The accounts of the own scope at `address`, whose header the caller read from the registry's
    /// scope account there. Only `create_own_scope` writes `ScopeKind::Own`, at the PDA of its
    /// creator, so another scope names no own accounts. The registry derives no address again.
    pub fn of_own_scope(address: Address, header: &ScopeHeader) -> Option<Self> {
        let own = header.kind() == Ok(ScopeKind::Own);

        own.then_some(Self { principal: header.creator, scope: address })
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

/// How a text names an address: a label of the book or an own label alone, or a derived name
/// beside the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Named<'n> {
    Alone(&'n str),
    Beside(&'n str),
}

impl<'r> Names<'r> {
    pub(crate) fn of(&self, address: &Address) -> Option<Named<'r>> {
        let own_label = || self.own.and_then(|own| own.label(address));
        if let Some(label) = self.book_label(address).or_else(own_label) {
            return Some(Named::Alone(label));
        }

        self.derived_name(address).map(|name| Named::Beside(&name.label))
    }

    fn book_label(&self, address: &Address) -> Option<&'r str> {
        let book = self.book?;
        let label = book.label_of(address)?;
        let principal = self.own.map(|own| own.principal);
        let entry = BookEntry { address, label, owner: &book.header.owner, principal: principal.as_ref() };

        entry.prints(cfg!(target_os = "solana")).then_some(label)
    }

    /// A derived label comes from a template, so it is checked as a label of no book.
    fn derived_name(&self, address: &Address) -> Option<&'r Name> {
        self.derived
            .iter()
            .find(|name| name.address == *address && check_label_for_address(address, &name.label, None).is_ok())
    }
}

/// An entry of the signer's book, and the principal whose own labels the text prints.
struct BookEntry<'e> {
    address: &'e Address,
    label: &'e str,
    owner: &'e Address,
    principal: Option<&'e Address>,
}

impl BookEntry<'_> {
    /// Whether the text prints the entry's label.
    ///
    /// The registry reads a book that only it writes, and `add_labels` checked each label with
    /// `check_label_for_address` for the book's owner. A book from before an own label was reserved
    /// can hold one, so onchain an entry that imitates an own label is no label. Offchain a book
    /// comes from an RPC or from a sample, so each label gets the whole check. An own label of the
    /// book names its owner, so with own labels of another principal it is no label: two addresses
    /// would read as `my vault`. Onchain the book's owner is the principal.
    fn prints(&self, onchain: bool) -> bool {
        let named_owner = self.principal.unwrap_or(self.owner);
        let imitates = imitates_own_label(self.address, self.label, named_owner);

        match onchain {
            true => !imitates,
            false => check_label_for_address(self.address, self.label, Some(self.owner)).is_ok() && !imitates,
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

    /// How the text names `address`, when a name holds it ([`Names::of`]).
    pub(crate) fn named(&self, address: &Address, column: Column) -> Option<String> {
        Some(match (self.names.of(address)?, column) {
            (Named::Alone(label), Column::Message) => printed_text(label),
            (Named::Alone(label), Column::Display) => label.to_owned(),
            (Named::Beside(label), Column::Message) => [base58(address).as_str(), " (", &quoted(label), ")"].concat(),
            (Named::Beside(label), Column::Display) => format!("{} ({:?})", base58(address), label),
        })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use intents_spec::registry::labels::{label_taken, LabelV1, LabelsHeaderV1};
    use intents_spec::wire::Index;
    use proptest::prelude::*;

    use super::*;

    fn address(byte: u8) -> Address {
        Address([byte; 32])
    }

    /// Short labels that often repeat, and the reserved and own labels.
    fn label() -> impl Strategy<Value = String> {
        let reserved = ["my vault", "My Scope", "Vault 1", "SOL", "none"].map(str::to_owned);

        prop_oneof!["[ab ]{1,3}", proptest::sample::select(reserved.to_vec())]
    }

    /// The entries that an add of the registry takes for the book of `owner`, in the order of the add:
    /// each label passes `check_label_for_address`, and the book holds each address and label once.
    fn book_entries(owner: &Address, wanted: Vec<(u8, String)>) -> Vec<LabelV1> {
        let mut entries: Vec<LabelV1> = wanted.into_iter().fold(Vec::new(), |mut entries, (byte, label)| {
            let held = entries.iter().map(|entry: &LabelV1| (entry.address, entry.label().unwrap_or_default()));
            let fresh = !entries.iter().any(|entry| entry.address == address(byte));

            if fresh && !label_taken(held, &address(byte), &label) {
                entries.extend(LabelV1::new(owner, address(byte), Index::new(0), &label).ok());
            }

            entries
        });
        entries.sort_by_key(|entry| entry.address.0);

        entries
    }

    fn printed(names: &Names<'_>, of: &Address) -> String {
        match names.of(of) {
            Some(Named::Alone(label)) => printed_text(label),
            Some(Named::Beside(label)) => [base58(of).as_str(), " (", &quoted(label), ")"].concat(),
            None => base58(of),
        }
    }

    proptest! {
        /// No two addresses print the same, over a book that the registry accepts, own accounts of a
        /// principal and another scope, and any derived names.
        #[test]
        fn no_two_addresses_print_the_same(
            wanted in proptest::collection::vec((0u8..8, label()), 0..8),
            derived in proptest::collection::vec((0u8..8, label()), 0..4),
            principal in 0u8..8,
            scope in 0u8..8,
            book_owner in 0u8..8,
        ) {
            prop_assume!(principal != scope);
            let owner = address(book_owner);
            let entries = book_entries(&owner, wanted);
            let header = LabelsHeaderV1 { authority: owner, owner, ..LabelsHeaderV1::default() };
            let derived: Vec<Name> = derived.into_iter().map(|(byte, label)| Name { address: address(byte), label }).collect();
            let names = Names {
                book: Some(Labels { header: &header, kinds: &[], entries: &entries }),
                own: Some(OwnAccounts { principal: address(principal), scope: address(scope) }),
                derived: &derived,
            };
            let texts: Vec<String> = (0u8..10).map(|byte| printed(&names, &address(byte))).collect();

            let mut unique = texts.clone();
            unique.sort();
            unique.dedup();

            prop_assert_eq!(unique.len(), texts.len(), "{:?}", texts);
        }
    }

    proptest! {
        /// A label that the registry adds to the book of `owner` imitates no own label, and the text
        /// prints it onchain and offchain alike. `my scope`, and an own label of another address,
        /// imitate one, and neither branch prints them.
        #[test]
        fn a_label_that_the_registry_adds_imitates_no_own_label(
            label in label(),
            labeled in 0u8..4,
            owner in 0u8..4,
        ) {
            let [labeled, owner] = [address(labeled), address(owner)];
            let entry = BookEntry { address: &labeled, label: &label, owner: &owner, principal: Some(&owner) };
            let imitates = imitates_own_label(&labeled, &label, &owner);

            if check_label_for_address(&labeled, &label, Some(&owner)).is_ok() {
                prop_assert!(!imitates);
                prop_assert!(entry.prints(true) && entry.prints(false));
            }

            let own_of_another = intents_spec::registry::labels::is_own_label(&label) && labeled != owner;
            if label.eq_ignore_ascii_case(OWN_SCOPE_LABEL) || own_of_another {
                prop_assert!(imitates);
                prop_assert!(!entry.prints(true) && !entry.prints(false));
            }
        }
    }

    #[test]
    fn a_book_label_wins_over_an_own_label() {
        let owner = address(1);
        let entries = book_entries(&owner, vec![(1, "Bunker 0".to_owned()), (2, "Main rules".to_owned())]);
        let header = LabelsHeaderV1 { authority: owner, owner, ..LabelsHeaderV1::default() };
        let names = Names {
            book: Some(Labels { header: &header, kinds: &[], entries: &entries }),
            own: Some(OwnAccounts { principal: owner, scope: address(2) }),
            derived: &[],
        };

        assert_eq!(names.of(&owner), Some(Named::Alone("Bunker 0")));
        assert_eq!(names.of(&address(2)), Some(Named::Alone("Main rules")));
        assert_eq!(Names { book: None, ..names }.of(&address(2)), Some(Named::Alone(OWN_SCOPE_LABEL)));
    }
}
