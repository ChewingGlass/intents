//! The signer's own labels in an intent's message (`DESIGN.md`, 4.5). Only the signer's book labels
//! an address, because a list that another party can change could rename a worthless mint `USDC`.
//!
//! The registry checks that any hinted entry comes from the same book.

use sdp_intents_engine::Chain;
use sdp_intents_render::{Name, NameSource};
use sdp_intents_spec::labels::{repeats_a_label, Labels};
use sdp_intents_spec::Address;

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
        .find(|signer| sdp_intents_registry_client::labels_address(signer, "").is_ok_and(|own| own == *book))
}

/// The hints for `text`, which rendered with the book's `entries` from [`book_names`]: each entry
/// whose label the text holds.
pub(crate) fn planned_labels(book: Option<&Address>, entries: &[Name], text: &str) -> Option<PlannedLabels> {
    let hints: Vec<u16> = entries
        .iter()
        .zip(0u16..)
        .filter(|(name, _)| text.contains(name.label.as_str()))
        .map(|(_, hint)| hint)
        .collect();

    Some(PlannedLabels { book: *book?, hints })
}

/// The book that an intent's message took labels from, and the index of each entry that it used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedLabels {
    pub book: Address,
    pub hints: Vec<u16>,
}

impl PlannedLabels {
    /// The `labels` argument of `check_intent_message` and `check_intent_digest`: the book, then
    /// each hint as a `u16`. Empty when the plan passes no book.
    pub fn check_argument(labels: Option<&Self>) -> Vec<u8> {
        labels.map_or_else(Vec::new, |labels| {
            labels.book.0.iter().copied().chain(labels.hints.iter().flat_map(|hint| hint.to_le_bytes())).collect()
        })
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
        assert_eq!(PlannedLabels::check_argument(Some(&labels)).len(), 34);
        assert_eq!(planned_labels(Some(&book), &names, "nothing").map(|labels| labels.hints), Some(Vec::new()));
        assert!(planned_labels(None, &names, "USDC").is_none());
    }
}
