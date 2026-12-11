use anchor_lang::prelude::*;
use sdp_intents_spec::wire::DocumentKind;

use super::VersionArgs;
use crate::error::RegistryError;
use crate::state::index::{self, Index, IndexAccount};
use crate::state::organization::OrganizationV1;

/// The rent of a removed list entry goes to `recipient`. An unlisting reads the implementation
/// index only as a key in the interface's list, so the approve authority can unlist an
/// implementation whose index no longer parses.
#[derive(Accounts)]
pub struct Unapprove {
    #[account(
        constraint = organization.authorizes(&interface_index.header()?.approve_authority, authority.address())
            @ RegistryError::WrongAuthority
    )]
    pub authority: Signer,
    #[account(address = interface_index.header()?.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(mut, constraint = interface_index.kind()? == DocumentKind::Interface @ RegistryError::WrongIndexKind)]
    pub interface_index: IndexAccount,
    #[account(mut)]
    pub implementation_index: UncheckedAccount,
    #[account(mut)]
    pub recipient: UncheckedAccount,
}

impl Unapprove {
    /// A version's approved bit is on the implementation's index, which must implement the
    /// interface.
    pub fn check_implementation(&self, version: Option<&VersionArgs>) -> Result<()> {
        if version.is_none() {
            return Ok(());
        }

        let data = index::load(self.implementation_index.account())?;
        let implementation = Index::parse(&data)?;
        implementation.require_kind(DocumentKind::Implementation)?;
        require!(implementation.header.interface == *self.interface_index.address(), RegistryError::WrongAccount);

        Ok(())
    }
}

/// Without a version, takes the implementation off the interface's list. With one, clears that
/// version's approved bit whether or not the list holds the implementation, so a stale bit is
/// clearable (F10).
pub fn unapprove(ctx: &mut Context<Unapprove>, version: Option<VersionArgs>) -> Result<()> {
    let accounts = &ctx.accounts;

    match version {
        None => {
            let mut interface_view = *accounts.interface_index.account();
            let implementation_index = accounts.implementation_index.address();

            index::remove_approved(&mut interface_view, accounts.recipient.account(), implementation_index)
        }
        Some(version) => {
            let mut implementation_view = *accounts.implementation_index.account();

            index::set_version_approved(&mut implementation_view, &version.semver(), false)
        }
    }
}
