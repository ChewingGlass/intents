//! A version of an implementation is approved when the interface's list holds the implementation
//! and the version's entry is approved. Only the interface's approve authority changes either.

use anchor_lang::prelude::*;

use super::VersionArgs;
use crate::error::RegistryError;
use crate::state::index::{self, unix_time, ImplementationIndex, Index, InterfaceIndex};
use crate::state::organization::OrganizationV1;
use crate::state::wire::{PodBool, PodU64};

/// `organization` is the interface's, which resolves an approve authority of `Address::default()`.
#[derive(Accounts)]
pub struct Approve {
    #[account(mut)]
    pub payer: Signer,
    #[account(address = interface_index.approve_authority(&organization) @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(address = interface_index.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(mut, address = implementation_index.interface @ RegistryError::WrongAccount)]
    pub interface_index: InterfaceIndex,
    #[account(mut)]
    pub implementation_index: ImplementationIndex,
    pub system_program: Program<System>,
}

/// Approves `version`, and lists the implementation when the interface does not list it. A listing
/// first clears the approved bit of every version, so it revives no earlier approval (F10). An
/// approval that changes nothing fails.
pub fn approve(ctx: &mut Context<Approve>, args: VersionArgs) -> Result<()> {
    let Approve { payer, interface_index, implementation_index, .. } = &mut ctx.accounts;

    if !Index::of(interface_index)?.approves(implementation_index.address()) {
        index::push_approved(interface_index, payer, implementation_index.address())?;
        index::clear_approvals(implementation_index)?;
    }

    let entry = index::live_entry_mut(implementation_index, &args.semver())?;
    require!(!entry.approved.get(), RegistryError::AlreadyApproved);
    entry.approved = PodBool::from(true);
    entry.released_at = PodU64::from(unix_time(&Clock::get()?)?);

    Ok(())
}
