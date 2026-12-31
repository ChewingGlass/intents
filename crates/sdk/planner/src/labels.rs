//! The signer's own labels in an intent's message (`DESIGN.md`, 4.5). Only the signer's book labels
//! an address, because a list that another party can change could rename a worthless mint `USDC`.
//!
//! The registry prints the labels of the book that `execute` names.

use intents_engine::Chain;
use intents_spec::registry::labels::Labels;
use intents_spec::Address;

use crate::PlanError;

/// `book` must be the list of the empty name of one of `signers`, which the registry keeps at the
/// address that it derives from the owner. A request names the book, so any other list fails, and
/// no caller can print a label that a third party chose. `None` is no book, or a book that nobody
/// created yet. A book whose labels `add_labels` would refuse fails: the renderer prints a book label
/// as it is stored, and a path with no onchain text check must not print a line break from an RPC.
pub(crate) fn own_book<'c, C: Chain>(
    chain: &'c C,
    book: Option<&Address>,
    signers: &[Address],
) -> Result<Option<Labels<'c>>, PlanError> {
    let Some(book) = book else { return Ok(None) };
    let owner = book_owner(book, signers).ok_or(PlanError::NotTheSignersBook(*book))?;
    let Some(account) = chain.account(book).filter(|account| *account.owner == crate::REGISTRY_PROGRAM) else {
        return Ok(None);
    };

    let labels = Labels::parse(account.data).map_err(|_| PlanError::NotABook(*book))?;
    labels.check().map_err(|_| PlanError::NotABook(*book))?;

    if labels.header.owner != owner {
        return Err(PlanError::NotTheSignersBook(*book));
    }

    Ok(Some(labels))
}

fn book_owner(book: &Address, signers: &[Address]) -> Option<Address> {
    signers
        .iter()
        .copied()
        .find(|signer| intents_registry_client::labels_address(signer, "").is_ok_and(|own| own == *book))
}

/// The book that an intent's message took labels from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedLabels {
    pub book: Address,
}

impl PlannedLabels {
    /// The book at `address`, which [`own_book`] read.
    pub(crate) fn of(address: Option<&Address>) -> Option<Self> {
        Some(Self { book: *address? })
    }
}
