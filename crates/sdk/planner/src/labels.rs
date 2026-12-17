//! The signer's own labels in an intent's message (`DESIGN.md`, 4.5). Only the signer's book labels
//! an address, because a list that another party can change could rename a worthless mint `USDC`.
//!
//! The registry checks that any hinted entry comes from the same book.

use intents_engine::Chain;
use intents_render::{printed_text, Name, NameSource};
use intents_spec::registry::labels::{repeats_a_label, Labels};
use intents_spec::Address;

use crate::PlanError;

/// `book` must be the list of the empty name of one of `signers`, which the registry keeps at the
/// address that it derives from the owner. A request names the book, so any other list fails, and
/// no caller can print a label that a third party chose.
pub(crate) fn book_names<C: Chain>(
    chain: &C,
    book: Option<&Address>,
    signers: &[Address],
) -> Result<Vec<Name>, PlanError> {
    let Some(book) = book else { return Ok(Vec::new()) };
    let owner = book_owner(book, signers).ok_or(PlanError::NotTheSignersBook(*book))?;
    let Some(account) = chain.account(book).filter(|account| *account.owner == crate::REGISTRY_PROGRAM) else {
        return Ok(Vec::new());
    };

    let labels = Labels::parse(account.data).map_err(|_| PlanError::NotABook(*book))?;

    if labels.header.owner != owner {
        return Err(PlanError::NotTheSignersBook(*book));
    }

    let names = labels
        .entries
        .iter()
        .map(|entry| {
            let label = entry.label().map_err(|_| PlanError::NotABook(*book))?;

            Ok(Name { address: entry.address, label: label.to_owned(), source: NameSource::SignersBook { owner } })
        })
        .collect::<Result<Vec<_>, PlanError>>()?;

    if repeats_a_label(names.iter().map(|name| (name.address, name.label.as_str()))) {
        return Err(PlanError::BookRepeatsALabel(*book));
    }

    Ok(names)
}

pub(crate) fn book_owner(book: &Address, signers: &[Address]) -> Option<Address> {
    signers
        .iter()
        .copied()
        .find(|signer| intents_registry_client::labels_address(signer, "").is_ok_and(|own| own == *book))
}

/// The hints for `text`, which rendered with the book's `entries` from [`book_names`]: each entry
/// whose label the text holds, and the entry that labels the book's owner. A program that adds lines
/// after the text can print that label in them.
pub(crate) fn planned_labels(book: Option<&Address>, entries: &[Name], text: &str) -> Option<PlannedLabels> {
    let names_owner = |name: &Name| name.source.book_owner() == Some(&name.address);
    let hints: Vec<u16> = entries
        .iter()
        .zip(0u16..)
        .filter(|(name, _)| text.contains(&printed_text(&name.label)) || names_owner(name))
        .map(|(_, hint)| hint)
        .collect();
    let owner_label = entries.iter().find(|name| names_owner(name)).map(|name| name.label.clone());

    Some(PlannedLabels { book: *book?, hints, owner_label })
}

/// The book that an intent's message took labels from, the index of each entry that it used, and
/// the label that a hinted entry gives the book's owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedLabels {
    pub book: Address,
    pub hints: Vec<u16>,
    pub owner_label: Option<String>,
}

impl PlannedLabels {
    /// `begin_inner_intent`'s `labels` in borsh: `0`, or `1`, the book, the count of hints and
    /// each hint.
    pub fn check_argument(labels: Option<&Self>) -> Result<Vec<u8>, PlanError> {
        let Some(labels) = labels else { return Ok(vec![0]) };
        let count = crate::output_intent::borsh_len(labels.hints.len())?;
        let hints = labels.hints.iter().flat_map(|hint| hint.to_le_bytes());

        Ok([1].into_iter().chain(labels.book.0).chain(count).chain(hints).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_each_entry_whose_label_the_text_holds() {
        let owner = Address([8; 32]);
        let names = [
            Name { address: Address([1; 32]), label: "USDC".to_owned(), source: NameSource::SignersBook { owner } },
            Name { address: Address([2; 32]), label: "Bob".to_owned(), source: NameSource::SignersBook { owner } },
        ];
        let book = Address([9; 32]);

        let labels = planned_labels(Some(&book), &names, "transfer 1 of USDC to someone").unwrap();
        assert_eq!(labels.hints, [0]);
        assert_eq!(PlannedLabels::check_argument(Some(&labels)).unwrap().len(), 1 + 32 + 4 + 2);
        assert_eq!(planned_labels(Some(&book), &names, "nothing").map(|labels| labels.hints), Some(Vec::new()));
        assert!(planned_labels(None, &names, "USDC").is_none());
    }

    #[test]
    fn hints_the_entry_when_the_message_escapes_its_label() {
        let owner = Address([8; 32]);
        let name = Name {
            address: Address([1; 32]),
            label: r#"Bob's "vault" \ savings"#.to_owned(),
            source: NameSource::SignersBook { owner },
        };
        let text = format!("send to {}", printed_text(&name.label));

        let labels = planned_labels(Some(&Address([9; 32])), &[name], &text).unwrap();

        assert_eq!(labels.hints, [0]);
    }

    #[test]
    fn hints_the_entry_that_labels_the_books_owner() {
        let owner = Address([8; 32]);
        let names = [
            Name { address: Address([1; 32]), label: "USDC".to_owned(), source: NameSource::SignersBook { owner } },
            Name { address: owner, label: "my vault".to_owned(), source: NameSource::SignersBook { owner } },
        ];

        let labels = planned_labels(Some(&Address([9; 32])), &names, "transfer 1 USDC to someone").unwrap();
        assert_eq!(labels.hints, [0, 1]);
        assert_eq!(labels.owner_label.as_deref(), Some("my vault"));
        let unnamed = planned_labels(Some(&Address([9; 32])), &names[..1], "nothing").unwrap();
        assert_eq!(unnamed.owner_label, None);
    }
}
