use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;

use super::VersionArgs;
use crate::error::RegistryError;
use crate::state::index::{self, Index, IndexAccount};
use crate::state::organization::OrganizationV1;
use crate::state::version;
use crate::state::wire::{PodBool, SemverV1};
use crate::state::{close, spec_address, stored_version};

#[allow(clippy::disallowed_types, reason = "the index selects the account type, and `holds_version` loads that type")]
type VersionOfIndexKind = UncheckedAccount;

/// Revokes a version: closes its account, which returns its rent to `recipient`, and marks its entry
/// in the index removed. The entry stays, so the version cannot be published again. The head
/// version stays until the head moves. The version account's kind follows the index, so a constraint
/// reads it by that kind.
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
    #[account(mut, constraint = holds_version(&index, &version, &_args.semver())? @ RegistryError::WrongDocumentId)]
    pub version: VersionOfIndexKind,
    /// Receives the rent of the version account.
    #[account(mut)]
    pub recipient: AddressOnly,
}

pub fn remove(ctx: &mut Context<Remove>, args: VersionArgs) -> Result<()> {
    let accounts = &mut ctx.accounts;
    let entry = index::live_entry_mut(&mut accounts.index, &args.semver())?;
    entry.removed = PodBool::from(true);
    entry.approved = PodBool::from(false);

    close(&mut accounts.version.account().clone(), &mut accounts.recipient.account().clone())
}

/// A version is removable when it is live and is not the head.
fn removable(index: &IndexAccount, version: &SemverV1) -> Result<bool> {
    Index::of(index)?.live_entry(version)?;

    Ok(!(index.has_head.get() && index.head == *version))
}

/// The version account holds the document of `version`, of the index's kind and id.
fn holds_version(index: &IndexAccount, account: &AccountView, version: &SemverV1) -> Result<bool> {
    let id = version::held_id(account, index.kind()?)?;

    Ok(id.publisher == spec_address(&index.organization)
        && id.name_hash == index.name_hash
        && stored_version(&id.version) == *version)
}
