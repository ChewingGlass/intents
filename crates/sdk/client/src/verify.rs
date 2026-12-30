//! Verifies a transaction for its signer: the planner's verifier, answered over RPC. A wallet calls
//! [`Client::verify_message`] with the message that it signs, of any version, and the message that
//! its plan shows.

use std::fmt;

use intents_planner::{
    estimated_fee, verify_transaction, AccountMap, Reviewer, Transaction, VerifiedIntent, VerifiedTransaction,
    VerifyStep,
};
use intents_spec::Address;

use crate::message::{LookupTable, WireMessage};
use crate::verify_rpc::VerificationAccounts;
use crate::{Client, ClientError};

/// Each `execute` needs its two version accounts, then the accounts that its recipe and its
/// message read. A plan of many intents asks for each kind in one call.
const MAX_FETCH_ROUNDS: usize = 8;

pub struct SigningInspection {
    transaction: Transaction,
    verified: VerifiedTransaction,
}

impl SigningInspection {
    pub fn transaction(&self) -> &Transaction {
        &self.transaction
    }

    pub fn verified(&self) -> &VerifiedTransaction {
        &self.verified
    }
}

/// A transaction that proves the message its signer expects, with every instruction other than
/// ComputeBudget ones inside a checked segment. Only [`Client::verify_message`] builds one.
#[derive(Debug)]
pub struct ProvenTransaction {
    message: String,
    intents: Vec<VerifiedIntent>,
}

impl ProvenTransaction {
    /// A transaction with no `execute` proves nothing, whatever message it renders.
    fn new(verified: VerifiedTransaction, expected: &str) -> Result<Self, Unproven> {
        if verified.intents.is_empty() {
            return Err(Unproven::NoIntent);
        }

        if !verified.unverified.is_empty() {
            return Err(Unproven::OutsideSegments(verified.unverified));
        }

        if verified.message != expected {
            return Err(Unproven::MessageDiffers);
        }

        Ok(Self { message: verified.message, intents: verified.intents })
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn intents(&self) -> &[VerifiedIntent] {
        &self.intents
    }
}

/// Why a transaction does not prove the message that its signer expects.
#[derive(Debug, PartialEq, Eq)]
pub enum Unproven {
    NoIntent,
    /// The positions of the instructions that no segment holds.
    OutsideSegments(Vec<usize>),
    MessageDiffers,
}

impl fmt::Display for Unproven {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoIntent => write!(f, "no execute proves it"),
            Self::OutsideSegments(positions) => {
                let positions: Vec<String> = positions.iter().map(usize::to_string).collect();
                write!(f, "instructions {} are outside every checked segment", positions.join(", "))
            }
            Self::MessageDiffers => write!(f, "it proves another message"),
        }
    }
}

impl Client {
    /// Refuses `message` unless it proves `expected`, the message that the plan shows, with every
    /// instruction in a checked segment. A signer calls this before it signs.
    pub fn verify_message(
        &self,
        message: &[u8],
        expected: &str,
        known: &[&[u8]],
        reviewer: Reviewer<'_>,
    ) -> Result<ProvenTransaction, ClientError> {
        let verified = self.inspect_signing_message(message, known, reviewer)?;

        ProvenTransaction::new(verified, expected).map_err(ClientError::Unproven)
    }

    /// The plan message that `message` proves, and the instructions that no segment holds, for a
    /// caller that reports them. It refuses nothing. `known` holds the intents that the signer
    /// knows, such as its plan's, which the message of a private intent renders from. Each message
    /// prints the labels of the book that its `execute` names, and the own labels of a principal
    /// that `reviewer` holds.
    pub fn inspect_message(
        &self,
        message: &[u8],
        known: &[&[u8]],
        reviewer: Reviewer<'_>,
    ) -> Result<VerifiedTransaction, ClientError> {
        let wire = WireMessage::parse(message)?;

        Ok(VerificationAccounts::Single(&self.rpc).inspect_message(&wire, known, reviewer)?.verified)
    }

    /// Reads the transaction's verification inputs from both signing RPC providers.
    pub fn inspect_signing_message(
        &self,
        message: &[u8],
        known: &[&[u8]],
        reviewer: Reviewer<'_>,
    ) -> Result<VerifiedTransaction, ClientError> {
        let wire = WireMessage::parse(message)?;

        Ok(self.inspect_signing_transaction(&wire, known, reviewer)?.verified)
    }

    /// Returns the transaction and its review from the same corroborated account reads.
    pub fn inspect_signing_transaction(
        &self,
        wire: &WireMessage,
        known: &[&[u8]],
        reviewer: Reviewer<'_>,
    ) -> Result<SigningInspection, ClientError> {
        VerificationAccounts::for_signing(self)?.inspect_message(wire, known, reviewer)
    }

    pub fn inspect(
        &self,
        transaction: &Transaction,
        known: &[&[u8]],
        reviewer: Reviewer<'_>,
    ) -> Result<VerifiedTransaction, ClientError> {
        let signatures = u64::try_from(transaction.signers().len()).unwrap_or(u64::MAX);
        let fee = estimated_fee(signatures, transaction.priority_fee_lamports);

        VerificationAccounts::Single(&self.rpc).verify_with_fee(transaction, known, fee, reviewer)
    }

    /// The transaction of `message`, with the addresses of its lookup tables read over RPC.
    pub fn decode(&self, message: &WireMessage) -> Result<Transaction, ClientError> {
        Ok(message.decode(&self.lookup_tables(&message.lookup_tables())?)?)
    }

    /// The lookup tables at `addresses`, in one call, or none for none.
    pub fn lookup_tables(&self, addresses: &[Address]) -> Result<Vec<LookupTable>, ClientError> {
        VerificationAccounts::Single(&self.rpc).lookup_tables(addresses)
    }
}

impl VerificationAccounts<'_> {
    fn inspect_message(
        &self,
        wire: &WireMessage,
        known: &[&[u8]],
        reviewer: Reviewer<'_>,
    ) -> Result<SigningInspection, ClientError> {
        let transaction = wire.decode(&self.lookup_tables(&wire.lookup_tables())?)?;
        let fee = wire.estimated_fee(transaction.priority_fee_lamports);
        let verified = self.verify_with_fee(&transaction, known, fee, reviewer)?;

        Ok(SigningInspection { transaction, verified })
    }

    fn verify_with_fee(
        &self,
        transaction: &Transaction,
        known: &[&[u8]],
        fee: u64,
        reviewer: Reviewer<'_>,
    ) -> Result<VerifiedTransaction, ClientError> {
        let mut accounts = AccountMap::default();

        for _ in 0..MAX_FETCH_ROUNDS {
            match verify_transaction(transaction, &accounts, known, fee, reviewer)? {
                VerifyStep::Fetch(addresses) => accounts.insert_fetched(&addresses, self.read(&addresses)?),
                VerifyStep::Done(verified) => return Ok(*verified),
            }
        }

        Err(ClientError::Decode("the verifier asked for accounts in more than 8 rounds".to_owned()))
    }

    pub(crate) fn lookup_tables(&self, addresses: &[Address]) -> Result<Vec<LookupTable>, ClientError> {
        if addresses.is_empty() {
            return Ok(Vec::new());
        }

        let fetched = self.read(addresses)?;

        let tables =
            addresses.iter().zip(&fetched).map(|(address, account)| LookupTable::read(*address, account.as_ref()));

        Ok(tables.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verified(intents: usize, unverified: Vec<usize>) -> VerifiedTransaction {
        let intent = VerifiedIntent { verify: 1, spend: None };

        VerifiedTransaction {
            message: "transfer".to_owned(),
            intents: vec![intent; intents],
            unverified,
            books: Vec::new(),
        }
    }

    #[test]
    fn a_transaction_that_proves_the_expected_message_passes() {
        let proven = ProvenTransaction::new(verified(1, vec![]), "transfer");

        assert!(proven.is_ok_and(|proven| proven.message() == "transfer" && proven.intents().len() == 1));
    }

    #[test]
    fn an_instruction_outside_every_segment_refuses_the_transaction() {
        let refused = ProvenTransaction::new(verified(1, vec![5]), "transfer").map(|_| ());

        assert_eq!(refused, Err(Unproven::OutsideSegments(vec![5])));
    }

    #[test]
    fn a_transaction_with_no_execute_refuses_even_when_its_message_matches() {
        let refused = ProvenTransaction::new(verified(0, vec![]), "transfer").map(|_| ());

        assert_eq!(refused, Err(Unproven::NoIntent));
    }

    #[test]
    fn another_message_refuses_the_transaction() {
        let refused = ProvenTransaction::new(verified(1, vec![]), "transfer 2").map(|_| ());

        assert_eq!(refused, Err(Unproven::MessageDiffers));
    }
}
