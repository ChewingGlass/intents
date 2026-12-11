//! A version of an implementation is approved when the interface's list holds the implementation
//! and the version's entry is approved. Only the interface's approve authority changes either.

use anchor_lang::prelude::*;
use sdp_intents_spec::wire::DocumentKind;

use super::VersionArgs;
use crate::error::RegistryError;
use crate::state::index::{self, Index, IndexAccount};
use crate::state::organization::OrganizationV1;

/// `organization` is the interface's, which resolves an approve authority of `Address::default()`.
#[derive(Accounts)]
pub struct Approve {
    #[account(mut)]
    pub payer: Signer,
    #[account(
        constraint = organization.authorizes(&interface_index.header()?.approve_authority, authority.address())
            @ RegistryError::WrongAuthority
    )]
    pub authority: Signer,
    #[account(address = interface_index.header()?.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(mut, constraint = interface_index.kind()? == DocumentKind::Interface @ RegistryError::WrongIndexKind)]
    pub interface_index: IndexAccount,
    #[account(
        mut,
        constraint = implementation_index.kind()? == DocumentKind::Implementation @ RegistryError::WrongIndexKind,
        constraint = implementation_index.header()?.interface == *interface_index.address()
            @ RegistryError::WrongAccount
    )]
    pub implementation_index: IndexAccount,
    pub system_program: Program<System>,
}

/// Approves `version`, and lists the implementation when the interface does not list it. A listing
/// first clears the approved bit of every version, so it revives no earlier approval (F10). An
/// approval that changes nothing fails.
pub fn approve(ctx: &mut Context<Approve>, args: VersionArgs) -> Result<()> {
    let accounts = &ctx.accounts;
    let version = args.semver();
    let listed = Index::parse(&accounts.interface_index.data()?)?.approves(accounts.implementation_index.address());
    let mut implementation_view = *accounts.implementation_index.account();

    if listed {
        let entry = *Index::parse(&accounts.implementation_index.data()?)?.live_entry(&version)?;
        require!(!entry.approved.get(), RegistryError::AlreadyApproved);
    } else {
        let mut interface_view = *accounts.interface_index.account();
        index::push_approved(&mut interface_view, accounts.payer.account(), accounts.implementation_index.address())?;
        index::clear_approvals(&mut implementation_view)?;
    }

    index::set_version_approved(&mut implementation_view, &version, true)
}
