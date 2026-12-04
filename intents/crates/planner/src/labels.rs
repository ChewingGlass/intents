//! The signer's own labels in an intent's message (`DESIGN.md`, 4.5). Only the signer's book labels
//! an address, because a list that another party can change could rename a worthless mint `USDC`.
//!
//! A message renders with the book's owner as "your vault", then every entry of the book as a name,
//! ahead of the derived names, so a signer's label wins. It applies to nested messages too, such as a multisig vote's transaction.
//! An entry whose address the text never prints changes nothing. So the registry, which applies
//! only the hinted entries, renders the same text when the hints hold every entry whose label the
//! text holds. A label that appears by chance costs a hint and changes no text.

use sdp_intents_engine::Chain;
use sdp_intents_render::{Name, OWN_VAULT_NAME};
use sdp_intents_spec::labels::Labels;
use sdp_intents_spec::Address;

use crate::PlanError;

/// The names that the signer's book gives a message: its owner, which the text calls "your vault",
/// and each entry, in entry order.
pub(crate) struct BookNames {
    pub(crate) owner: Option<Name>,
    pub(crate) entries: Vec<Name>,
}

impl BookNames {
    /// The owner first, so that a label of the owner's own address loses to "your vault".
    pub(crate) fn all(self) -> impl Iterator<Item = Name> {
        self.owner.into_iter().chain(self.entries)
    }
}

/// `book` must be the list of the empty name of one of `signers`, which the registry keeps at the
/// address that it derives from the owner. A request names the book, so any other list fails, and
/// no caller can print a label that a third party chose. A signer with no book yet has no entries,
/// and its text still calls it "your vault".
pub(crate) fn book_names<C: Chain>(
    chain: &C,
    book: Option<&Address>,
    signers: &[Address],
) -> Result<BookNames, PlanError> {
    let Some(book) = book else { return Ok(BookNames { owner: None, entries: Vec::new() }) };
    let owner = signers
        .iter()
        .copied()
        .find(|signer| sdp_intents_registry_client::labels_address(signer, "").is_ok_and(|own| own == *book))
        .ok_or(PlanError::NotTheSignersBook(*book))?;
    let owner_name = Name { address: owner, label: OWN_VAULT_NAME.to_owned() };

    let Some(account) = chain.account(book).filter(|account| *account.owner == crate::REGISTRY_PROGRAM) else {
        return Ok(BookNames { owner: Some(owner_name), entries: Vec::new() });
    };

    let labels = Labels::parse(account.data).map_err(|_| PlanError::NotABook(*book))?;

    if labels.header.owner != owner {
        return Err(PlanError::NotTheSignersBook(*book));
    }

    let entries = labels
        .entries
        .iter()
        .map(|entry| {
            let label = entry.label().map_err(|_| PlanError::NotABook(*book))?;

            Ok(Name { address: entry.address, label: label.to_owned() })
        })
        .collect::<Result<Vec<_>, PlanError>>()?;

    Ok(BookNames { owner: Some(owner_name), entries })
}

/// The hints for `text`, which rendered with the book's `entries` from [`book_names`]: each entry
/// whose label the text holds. A signer's book always passes, so that the registry names its owner
/// "your vault" too.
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

    /// A book passes even with no hint, so that the registry names its owner.
    #[test]
    fn hints_each_entry_whose_label_the_text_holds() {
        let names = [
            Name { address: Address([1; 32]), label: "USDC".to_owned() },
            Name { address: Address([2; 32]), label: "Bob".to_owned() },
        ];
        let book = Address([9; 32]);

        let labels = planned_labels(Some(&book), &names, "transfer 1 of USDC to someone").unwrap();
        assert_eq!(labels.hints, [0]);
        assert_eq!(PlannedLabels::check_argument(Some(&labels)).len(), 34);
        assert_eq!(planned_labels(Some(&book), &names, "nothing").map(|labels| labels.hints), Some(Vec::new()));
        assert!(planned_labels(None, &names, "USDC").is_none());
    }
}
