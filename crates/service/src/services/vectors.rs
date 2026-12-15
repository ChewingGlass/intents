mod buffer;
mod cancel;
mod discovery;
mod execution;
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
