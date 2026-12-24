use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;

use super::VersionArgs;
use crate::error::RegistryError;
use crate::state::index::{self, Index, IndexAccount};
use crate::state::organization::OrganizationV1;
use crate::state::version::AnyVersion;
use crate::state::wire::{PodBool, SemverV1};

/// Revokes a version: closes its account, which returns its rent to `recipient`, and marks its entry
/// in the index removed. The entry stays, so the version cannot be published again. The head
/// version stays until the head moves.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_args: VersionArgs)]
pub struct Remove {
    #[account(address = index.update_authority(&organization) @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(address = index.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(mut, constraint = removable(&index, &_args.semver())? @ RegistryError::RemovesHead)]
    pub index: IndexAccount,
    #[account(mut, address = index.version_address(&_args.semver())? @ RegistryError::WrongDocumentId, close = recipient)]
    pub version: AnyVersion,
    /// Receives the rent of the version account.
    #[account(mut)]
    pub recipient: AddressOnly,
}

pub fn remove(ctx: &mut Context<Remove>, args: VersionArgs) -> Result<()> {
    let entry = index::live_entry_mut(&mut ctx.accounts.index, &args.semver())?;
    entry.removed = PodBool::from(true);
    entry.approved = PodBool::from(false);

    Ok(())
}

/// A version is removable when it is live and is not the head.
fn removable(index: &IndexAccount, version: &SemverV1) -> Result<bool> {
    Index::of(index)?.live_entry(version)?;

    Ok(!(index.has_head.get() && index.head == *version))
}
