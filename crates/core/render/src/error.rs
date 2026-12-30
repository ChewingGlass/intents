#[cfg(not(target_os = "solana"))]
use core::fmt;

use intents_spec::{Address, SpecError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderError {
    Spec(SpecError),
    BadTemplate,
    UnsafeText,
    /// A value names an account that the caller did not load.
    Unresolved,
    NotAMint(Address),
    /// An intent output has no nested intent text.
    NoNestedIntent,
    /// A nested intent states or holds an intent of its own.
    NestedIntent,
    /// The message has no place for an input that reads an output of an earlier step.
    ChainedInputOmitted,
    /// A stated intent does not bind to its documents.
    Engine(intents_engine::EngineError),
    /// A string input reads as an own label, such as `my vault`, so it would print the same bytes.
    OwnLabelText,
}

impl From<intents_engine::EngineError> for RenderError {
    fn from(error: intents_engine::EngineError) -> Self {
        Self::Engine(error)
    }
}

impl From<SpecError> for RenderError {
    fn from(error: SpecError) -> Self {
        Self::Spec(error)
    }
}

#[cfg(not(target_os = "solana"))]
impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spec(error) => write!(f, "{error}"),
            Self::BadTemplate => f.write_str("a template does not parse"),
            Self::UnsafeText => f.write_str("the message holds text that is not printable ASCII"),
            Self::Unresolved => f.write_str("a value names an account that is not loaded"),
            Self::NotAMint(address) => write!(f, "{} is not a mint", crate::base58(address)),
            Self::NestedIntent => f.write_str("a nested intent holds an intent of its own"),
            Self::NoNestedIntent => f.write_str("an intent output has no nested intent text"),
            Self::ChainedInputOmitted => {
                f.write_str("the message does not print an input that reads an output of an earlier step")
            }
            Self::Engine(error) => write!(f, "{error}"),
            Self::OwnLabelText => f.write_str(
                "a text input reads as \"my vault\", \"my scope\" or \"Vault <n>\", which a message prints only for the \
                 signer's own accounts. Choose another text",
            ),
        }
    }
}
