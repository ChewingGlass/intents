use intents_check_call::vector::CallError;

use crate::ErrorCode;

mod before_text;
mod buffer;
mod cancel;
mod chain_reads;
mod create;
mod discovery;
mod guard_setup;
mod known_guard;
mod prepare;
#[cfg(test)]
mod prepare_tests;
mod relay;
mod scheme;
mod scope_policy;
mod setup;
mod slot;
mod state;
mod stranding;
mod submit;

pub(crate) use cancel::{cancel, Cancel, PreparedCancel};
pub(crate) use create::{create, Create, Created};
pub(crate) use discovery::{discover, Discovered, Discovery};
#[cfg(test)]
pub(crate) use prepare::StepBuilder;
pub(crate) use prepare::{prepare, Prepare, Prepared};
pub(crate) use relay::{relay, Relay, Relayed};
pub(crate) use setup::{setup, ScopeSetupMessages, Setup};
pub use state::VectorStore;
pub(crate) use submit::{submit, Submit, Submitted};
#[cfg(test)]
pub(crate) use {discovery::WalletCard, scheme::Scheme, submit::SubmittedMessageBytes};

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
