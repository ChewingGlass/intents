//! The form of a Vector transaction that its owner reviews. A key that the caller generated for a
//! new account signs only a transaction whose form equals the reviewed one, with the owner's
//! signature in its `Verify`. The onchain verifier then checks that signature over the text that it
//! renders from the same transaction.
//!
//! The form leaves out what `submit` sets after the review: the blockhash, the ComputeBudget
//! instructions, the message account of `Verify` and the owner's signature. The message account is
//! a hash of the transaction, and `Verify` fails when it is wrong.

use core::fmt;

use sdp_intents_planner::{Budget, Transaction};
use sdp_intents_spec::Address;

/// The message account of `Verify` before `bind_message` sets it.
pub const MESSAGE_PLACEHOLDER: Address = Address([255; 32]);
const ED25519_SIGNATURE: usize = 64;
const MESSAGE_ACCOUNT: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalError {
    NoVerify,
    NoMessageAccount,
    NoSignature,
    /// A co-signed transaction pays no priority fee, because the form leaves out the budget.
    PriorityFee,
}

impl fmt::Display for ApprovalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::NoVerify => "the transaction has no Vector Verify",
            Self::NoMessageAccount => "the Vector Verify has no message account",
            Self::NoSignature => "the Vector Verify holds no Ed25519 signature",
            Self::PriorityFee => "a co-signed Vector transaction pays no priority fee",
        };

        formatter.write_str(text)
    }
}

/// A Vector transaction in its reviewed form. [`ReviewedVector::of_unsigned`] and
/// [`SignedVector::split`] are its only constructors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewedVector(Transaction);

impl ReviewedVector {
    /// The form of the unsigned transaction that `prepare` answers and the owner reviews.
    pub fn of_unsigned(transaction: &Transaction) -> Result<Self, ApprovalError> {
        let mut reviewed = Transaction {
            instructions: transaction.instructions.iter().filter(|ix| !ix.is_budget()).cloned().collect(),
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
            ..transaction.clone()
        };
        let verify = reviewed.instructions.first_mut().ok_or(ApprovalError::NoVerify)?;
        verify.accounts.get_mut(MESSAGE_ACCOUNT).ok_or(ApprovalError::NoMessageAccount)?.address = MESSAGE_PLACEHOLDER;

        Ok(Self(reviewed))
    }

    pub fn transaction(&self) -> &Transaction {
        &self.0
    }
}

/// A submitted Vector transaction: its reviewed form and the owner's Ed25519 signature, which
/// `Verify` holds at the end of its data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedVector {
    pub reviewed: ReviewedVector,
    pub signature: [u8; 64],
}

impl SignedVector {
    pub fn split(transaction: &Transaction) -> Result<Self, ApprovalError> {
        if transaction.priority_fee_lamports != 0 {
            return Err(ApprovalError::PriorityFee);
        }

        let mut unsigned = transaction.clone();
        let verify = unsigned.instructions.iter_mut().find(|ix| !ix.is_budget()).ok_or(ApprovalError::NoVerify)?;
        let start = verify.data.len().checked_sub(ED25519_SIGNATURE).ok_or(ApprovalError::NoSignature)?;
        let signature = verify.data.split_off(start).try_into().map_err(|_| ApprovalError::NoSignature)?;

        Ok(Self { reviewed: ReviewedVector::of_unsigned(&unsigned)?, signature })
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_planner::{AccountMeta, Instruction};
    use sdp_intents_spec::AccountRole;

    use super::*;

    const SIGNATURE: [u8; 64] = [4; 64];

    fn instruction(program: u8, data: Vec<u8>) -> Instruction {
        let meta = |byte| AccountMeta { address: Address([byte; 32]), role: AccountRole::Readonly };

        Instruction { program: Address([program; 32]), accounts: vec![meta(1), meta(2)], data }
    }

    fn unsigned() -> Transaction {
        let mut verify = instruction(9, vec![0, 1, 2]);
        verify.accounts[MESSAGE_ACCOUNT].address = MESSAGE_PLACEHOLDER;

        Transaction {
            fee_payer: Address([3; 32]),
            instructions: vec![verify, instruction(8, vec![0]), instruction(8, vec![1])],
            budget: Budget { compute_unit_limit: 200_000, ..Budget::MAXIMUM },
            priority_fee_lamports: 0,
        }
    }

    /// The signed transaction that `submit` builds: the signature after the data, a bound message
    /// account and another budget.
    fn submitted() -> Transaction {
        let mut submitted = Transaction { budget: Budget::MAXIMUM, ..unsigned() };
        submitted.instructions[0].data.extend_from_slice(&SIGNATURE);
        submitted.instructions[0].accounts[MESSAGE_ACCOUNT].address = Address([7; 32]);

        submitted
    }

    #[test]
    fn a_submitted_transaction_has_the_reviewed_form_and_the_signature() {
        let signed = SignedVector::split(&submitted()).unwrap();

        assert_eq!(signed.reviewed, ReviewedVector::of_unsigned(&unsigned()).unwrap());
        assert_eq!(signed.signature, SIGNATURE);
    }

    /// A changed instruction, fee payer or account changes the form. A priority fee is refused.
    #[test]
    fn every_other_change_changes_the_form() {
        let reviewed = ReviewedVector::of_unsigned(&unsigned()).unwrap();
        let form = |transaction: &Transaction| SignedVector::split(transaction).map(|signed| signed.reviewed);

        let mut appended = submitted();
        appended.instructions.push(instruction(6, vec![]));
        let mut written = submitted();
        written.instructions[2].accounts[0].role = AccountRole::Writable;
        let paid_by_another = Transaction { fee_payer: Address([5; 32]), ..submitted() };
        for changed in [appended, written, paid_by_another] {
            assert_ne!(form(&changed).unwrap(), reviewed);
        }

        let priced = Transaction { priority_fee_lamports: 1, ..submitted() };
        assert_eq!(form(&priced), Err(ApprovalError::PriorityFee));
    }
}
