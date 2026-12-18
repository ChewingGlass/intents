use intents_spec::Address;

use crate::json::base58;
use crate::PlanError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyError {
    Plan(PlanError),
    /// The `execute` at this position has data or accounts that do not decode.
    BadExecute(usize),
    /// A step of the `execute` at this position is not whole: its supplied instructions do not
    /// decode, or its part does not render.
    BadSegment(usize),
    /// A step of the `execute` at this position states a bump that is not the canonical bump of a
    /// program address of its implementation.
    NonCanonicalBump(usize),
    /// An `execute` names another fee payer than the transaction's.
    WrongFeePayer(usize),
    /// The `execute` instructions name different rent payers.
    PayersDiffer,
    /// The `execute` instructions name different expiries.
    ExpiriesDiffer,
    /// A step of the `execute` at this position holds a private intent with its private inputs
    /// blanked, and the caller knows no intent that blanks to it, so the message cannot be read.
    PrivateIntentUnknown(usize),
    /// The account is not the registry's version account of the document that the intent names.
    NotAVersion(Address),
}

impl From<PlanError> for VerifyError {
    fn from(error: PlanError) -> Self {
        Self::Plan(error)
    }
}

impl core::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Plan(error) => write!(f, "{error}"),
            Self::BadExecute(position) => write!(f, "the execute at {position} does not decode"),
            Self::BadSegment(position) => write!(f, "a step of the execute at {position} is not whole"),
            Self::NonCanonicalBump(position) => {
                write!(f, "the execute at {position} states a bump that is not canonical")
            }
            Self::WrongFeePayer(position) => write!(f, "the execute at {position} names another fee payer"),
            Self::PayersDiffer => f.write_str("the execute instructions name different rent payers"),
            Self::ExpiriesDiffer => f.write_str("the execute instructions name different expiries"),
            Self::PrivateIntentUnknown(position) => {
                write!(f, "the execute at {position} holds a private intent, and the caller knows none that it blanks")
            }
            Self::NotAVersion(address) => write!(f, "{} is not the version account of its document", base58(address)),
        }
    }
}

impl std::error::Error for VerifyError {}
