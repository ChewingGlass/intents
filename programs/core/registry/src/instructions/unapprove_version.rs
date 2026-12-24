use anchor_lang::prelude::*;

use super::VersionArgs;
use crate::error::RegistryError;
use crate::state::index::{self, ImplementationIndex, InterfaceIndex};
use crate::state::organization::OrganizationV1;
use crate::state::wire::PodBool;

#[derive(Accounts)]
pub struct UnapproveVersion {
    #[account(address = interface_index.approve_authority(&organization) @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(address = interface_index.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(address = implementation_index.interface @ RegistryError::WrongAccount)]
    pub interface_index: InterfaceIndex,
    #[account(mut)]
    pub implementation_index: ImplementationIndex,
}

/// Clears the approved bit of `version` whether or not the list holds the implementation, so a
/// stale bit is clearable (F10).
pub fn unapprove_version(ctx: &mut Context<UnapproveVersion>, args: VersionArgs) -> Result<()> {
    let entry = index::live_entry_mut(&mut ctx.accounts.implementation_index, &args.semver())?;
    entry.approved = PodBool::from(false);

    Ok(())
}
