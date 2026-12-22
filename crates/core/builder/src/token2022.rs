//! Token-2022 transfers, for every builder that moves a Token-2022 mint.
//!
//! - [`transfer_checked`] adds a whole transfer between two owners' ATAs: an idempotent create of the
//!   destination ATA, the memo, and `transferChecked` with the accounts of the mint's hook.
//! - [`preconditions::check`] refuses a transfer that Token-2022 fails or that the builder does not
//!   support, so a caller gets a [`Refusal`] instead of a failed simulation. [`MintRules`] reads
//!   what the mint's extensions require of any transfer.
//! - [`hook_accounts`] resolves the extra accounts of a transfer hook over `MoreAccounts` rounds, for
//!   a transfer that another program makes, such as a swap into a pool's vault.
//! - [`token_data`] reads mints and token accounts with extensions in place.
//!
//! The module needs the `token2022` feature.

pub mod extra_metas;
pub mod hook;
pub mod preconditions;
mod refusal;
pub mod token_data;
mod transfer;

pub use hook::{hook_accounts, AccountBytes, HookTransfer, UncheckedDataAccount};
pub use preconditions::{MintRules, Token2022State, TransferAccounts};
pub use refusal::{Refusal, Stop};
pub use transfer::transfer_checked;
