use intents_check_call::vector::CallError;

use crate::ErrorCode;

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

pub(crate) use cancel::{cancel, Cancel, PreparedCancel};
pub(crate) use discovery::{discover, Discovered, Discovery};
pub(crate) use execution::{create, prepare, submit, Create, Created, Prepare, Prepared, Submit, Submitted};
pub(crate) use relay::{relay, Relay, Relayed};
pub(crate) use setup::{setup, ScopeSetupMessages, Setup};
pub use state::VectorStore;
#[cfg(test)]
pub(crate) use {discovery::WalletCard, execution::SubmittedMessageBytes, scheme::Scheme};

fn refused(reason: impl Into<String>) -> crate::ServiceError {
    crate::ServiceError::refused(ErrorCode::VectorWallet, reason)
}

impl From<CallError> for crate::ServiceError {
    fn from(error: CallError) -> Self {
        match &error {
            CallError::TextTooLong { .. } => Self::refused(ErrorCode::DoesNotFit, error.to_string()),
            CallError::AdministrationRelayFee => Self::refused(ErrorCode::RelayUnavailable, error.to_string()),
            CallError::NewSignerIsWallet { .. }
            | CallError::NewSignerUnsigned { .. }
            | CallError::OtherSigner { .. }
            | CallError::Invalid(_) => refused(error),
        }
    }
}
