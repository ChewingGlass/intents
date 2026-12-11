//! Only the handler and its entry in `lib.rs` depend on `devnet`. The `#[program]` macro re-exports
//! the accounts struct of a handler without its `cfg`, so the struct stays in every build.

use anchor_lang::prelude::*;

use crate::error::RegistryError;
use crate::state::buffer::BufferV1;
use crate::state::config::RegistryConfigV1;
use crate::state::index::VersionIndexV1;
use crate::state::version::{CircuitV1, ImplementationV1, InterfaceV1};
use crate::state::CONFIG_SEED;

/// The accounts that the devnet wipe closes. Every other discriminator stays, such as the config,
/// an organization, a label book and an intent scratch account.
const DOCUMENT_DISCRIMINATORS: [&[u8]; 5] = [
    VersionIndexV1::DISCRIMINATOR,
    InterfaceV1::DISCRIMINATOR,
    ImplementationV1::DISCRIMINATOR,
    CircuitV1::DISCRIMINATOR,
    BufferV1::DISCRIMINATOR,
];

/// Temporary. Closes one index, version or buffer account for the devnet wipe to sdp-intents@2, and
/// sends its rent to `recipient`. It reads only the discriminator, because no old document decodes.
/// A later deploy removes it after the wipe.
#[derive(Accounts)]
pub struct CloseDocumentAccount {
    #[account(seeds = [CONFIG_SEED], bump)]
    pub config: Account<RegistryConfigV1>,
    #[account(address = config.admin @ RegistryError::WrongAuthority)]
    pub admin: Signer,
    #[account(
        mut,
        owner = crate::ID @ RegistryError::WrongAccount,
        constraint = holds_document(&account)? @ RegistryError::WrongAccount
    )]
    pub account: UncheckedAccount,
    #[account(mut)]
    pub recipient: UncheckedAccount,
}

#[cfg(feature = "devnet")]
pub fn close_document_account(ctx: &mut Context<CloseDocumentAccount>) -> Result<()> {
    let mut account = *ctx.accounts.account.account();
    let mut recipient = *ctx.accounts.recipient.account();

    crate::state::close(&mut account, &mut recipient)
}

fn holds_document(account: &UncheckedAccount) -> Result<bool> {
    let data = account.try_borrow()?;

    Ok(DOCUMENT_DISCRIMINATORS.iter().any(|discriminator| data.get(..discriminator.len()) == Some(*discriminator)))
}
