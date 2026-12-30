use serde_json::{json, Value};

use intents_message::{LookupTable, WireMessage};
use intents_planner::json::{base58, verified_json};
use intents_planner::{AccountMap, Reviewer, Transaction, VerifiedTransaction, VerifyStep};
use intents_spec::Address;

use crate::{Input, InputError};
/// What the verifier needs next, or what it found.
#[derive(Debug)]
pub enum Step {
    Fetch(Vec<Address>),
    Verified(Box<VerifiedTransaction>),
}

#[derive(Debug)]
pub enum StepError {
    Input(InputError),
    Message(intents_message::MessageError),
    Verify(intents_planner::VerifyError),
    /// The text prints the labels of a book that is not the own book of the reviewer, or of a book
    /// with no reviewer named, as the CLI refuses it (`check_reviewing_book`).
    NotReviewersBook,
}

impl StepError {
    fn code(&self) -> &'static str {
        match self {
            Self::Input(_) => "badInput",
            Self::Message(_) => "badMessage",
            Self::Verify(_) => "doesNotVerify",
            Self::NotReviewersBook => "notReviewersBook",
        }
    }
}

impl core::fmt::Display for StepError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Input(error) => write!(f, "{error}"),
            Self::Message(error) => write!(f, "{error}"),
            Self::Verify(error) => write!(f, "the transaction does not verify: {error}"),
            Self::NotReviewersBook => {
                f.write_str("the text prints the labels of a book that is not the own book of the reviewer")
            }
        }
    }
}

pub(crate) enum DecodedMessage {
    Fetch(Vec<Address>),
    Transaction(Box<Decoded>),
}

pub(crate) struct Decoded {
    pub(crate) transaction: Transaction,
    pub(crate) wire: WireMessage,
}

pub(crate) fn decode_message(input: &Input) -> Result<DecodedMessage, StepError> {
    let message = WireMessage::parse(&input.message).map_err(StepError::Message)?;
    let table_addresses = message.lookup_tables();
    let missing_tables: Vec<Address> =
        table_addresses.iter().filter(|address| input.account(address).is_none()).copied().collect();

    if !missing_tables.is_empty() {
        return Ok(DecodedMessage::Fetch(missing_tables));
    }

    let tables = table_addresses
        .iter()
        .map(|address| LookupTable::read(*address, input.account(address).flatten()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(StepError::Message)?;

    let transaction = message.decode(&tables).map_err(StepError::Message)?;

    Ok(DecodedMessage::Transaction(Box::new(Decoded { transaction, wire: message })))
}

pub fn step(input: &Input) -> Result<Step, StepError> {
    let decoded = match decode_message(input)? {
        DecodedMessage::Fetch(addresses) => return Ok(Step::Fetch(addresses)),
        DecodedMessage::Transaction(decoded) => decoded,
    };

    match verify_decoded(input, &decoded, &input.intents, Reviewer::of(&input.reviewer))? {
        Step::Verified(verified) if !reviewers_books(&verified.books, &input.reviewer) => {
            Err(StepError::NotReviewersBook)
        }
        step @ (Step::Fetch(_) | Step::Verified(_)) => Ok(step),
    }
}

/// Whether each book is the own book of an account of `reviewer`. A text that names a book needs a
/// reviewer, because only the reviewer's own labels can print in its text.
fn reviewers_books(books: &[Address], reviewer: &[Address]) -> bool {
    let own = |book: &Address| {
        reviewer
            .iter()
            .any(|account| intents_registry_client::labels_address(account, "").is_ok_and(|own| own == *book))
    };

    books.iter().all(own)
}

/// The verified transaction, whose text prints the own labels of a principal that `reviewer` holds.
pub(crate) fn verify_decoded(
    input: &Input,
    decoded: &Decoded,
    known: &[Vec<u8>],
    reviewer: Reviewer<'_>,
) -> Result<Step, StepError> {
    let mut accounts = AccountMap::default();
    let (addresses, fetched): (Vec<Address>, Vec<_>) = input.accounts.iter().cloned().unzip();
    accounts.insert_fetched(&addresses, fetched);

    let known: Vec<&[u8]> = known.iter().map(Vec::as_slice).collect();
    let fee = decoded.wire.estimated_fee(decoded.transaction.priority_fee_lamports);

    match intents_planner::verify_transaction(&decoded.transaction, &accounts, &known, fee, reviewer)
        .map_err(StepError::Verify)?
    {
        VerifyStep::Fetch(addresses) => Ok(Step::Fetch(addresses)),
        VerifyStep::Done(verified) => Ok(Step::Verified(verified)),
    }
}

pub(crate) fn step_json(bytes: &[u8]) -> Value {
    let answer = Input::parse(bytes).map_err(StepError::Input).and_then(|input| step(&input));

    match answer {
        Ok(Step::Fetch(addresses)) => json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() }),
        Ok(Step::Verified(verified)) => json!({ "verified": verified_json(&verified) }),
        Err(error) => json!({ "error": { "code": error.code(), "message": error.to_string() } }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_prints_only_the_books_of_its_reviewer() {
        let [owner, other] = [Address([1; 32]), Address([2; 32])];
        let book = intents_registry_client::labels_address(&owner, "").unwrap();
        let other_book = intents_registry_client::labels_address(&other, "").unwrap();

        assert!(reviewers_books(&[], &[]));
        assert!(reviewers_books(&[book], &[owner]));
        assert!(reviewers_books(&[book, other_book], &[owner, other]));
        assert!(!reviewers_books(&[book], &[]));
        assert!(!reviewers_books(&[other_book], &[owner]));
    }
}
