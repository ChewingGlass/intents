use intents_check_call::vector::CallError;

use crate::error::DOES_NOT_FIT;

mod buffer;
mod cancel;
mod discovery;
mod execution;
mod known_guard;
#[cfg(test)]
mod prepare_tests;
mod relay;
mod scheme;
mod setup;
mod slot;
mod state;

pub(crate) use cancel::{cancel, Cancel};
pub(crate) use discovery::{discover, Discovery};
pub(crate) use execution::{create, prepare, submit, Create, Prepare, Submit};
pub(crate) use relay::{relay, Relay};
pub(crate) use setup::{setup, Setup};
pub use state::VectorStore;

fn refused(reason: impl Into<String>) -> crate::ServiceError {
    crate::ServiceError::refused("vectorWallet", reason)
}

impl From<CallError> for crate::ServiceError {
    fn from(error: CallError) -> Self {
        match &error {
            CallError::TextTooLong { .. } => Self::refused(DOES_NOT_FIT, error.to_string()),
            CallError::NewSignerIsWallet { .. }
            | CallError::NewSignerUnsigned { .. }
            | CallError::OtherSigner { .. }
            | CallError::Invalid(_) => refused(error),
        }
    }
}
