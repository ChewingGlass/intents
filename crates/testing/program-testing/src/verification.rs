use anchor_v2_testing::litesvm::LiteSVM;

use intents_planner::{
    verify_transaction, AccountMap, Reviewer, Transaction, VerifiedTransaction, VerifyError, VerifyStep,
};

use crate::fetch;
/// Verifies `transaction` as a signer that names no reviewer does, answering each fetch from `svm`.
/// The text prints no own label, and the signer knows no private intent.
pub fn verify(svm: &LiteSVM, transaction: &Transaction) -> Result<VerifiedTransaction, VerifyError> {
    verify_known(svm, transaction, &[])
}

/// [`verify`] for a signer that knows the whole intents in `known`.
pub fn verify_known(
    svm: &LiteSVM,
    transaction: &Transaction,
    known: &[&[u8]],
) -> Result<VerifiedTransaction, VerifyError> {
    verify_reviewed(svm, transaction, known, Reviewer::NOBODY)
}

/// Verifies `transaction` as `reviewer` reads it.
pub fn verify_reviewed(
    svm: &LiteSVM,
    transaction: &Transaction,
    known: &[&[u8]],
    reviewer: Reviewer<'_>,
) -> Result<VerifiedTransaction, VerifyError> {
    let mut accounts = AccountMap::default();

    loop {
        match verify_transaction(transaction, &accounts, known, transaction.fee(), reviewer)? {
            VerifyStep::Fetch(addresses) => {
                let fetched = addresses.iter().map(|address| fetch(svm, address)).collect();
                accounts.insert_fetched(&addresses, fetched);
            }
            VerifyStep::Done(verified) => return Ok(*verified),
        }
    }
}
