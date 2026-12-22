use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;

use super::VersionArgs;
use crate::error::RegistryError;
use crate::state::index::{self, ImplementationIndex, InterfaceIndex};
use crate::state::organization::OrganizationV1;
use crate::state::wire::PodBool;

#[allow(clippy::disallowed_types, reason = "an unlisting accepts an index that no longer parses")]
type UnparsedIndex = UncheckedAccount;

/// The rent of a removed list entry goes to `recipient`. An unlisting reads the implementation
/// index only as a key in the interface's list, so the approve authority can unlist an
/// implementation whose index no longer parses.
#[derive(Accounts)]
pub struct Unapprove {
    #[account(address = interface_index.approve_authority(&organization) @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(address = interface_index.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(mut)]
    pub interface_index: InterfaceIndex,
    #[account(mut)]
    pub implementation_index: UnparsedIndex,
    #[account(mut)]
    pub recipient: AddressOnly,
}

impl Unapprove {
    /// A version's approved bit is on the implementation's index, which must implement the
    /// interface.
    pub fn check_implementation(&self, version: Option<&VersionArgs>) -> Result<()> {
        if version.is_none() {
            return Ok(());
        }

        let implementation = ImplementationIndex::load(*self.implementation_index.account())?;
        require!(implementation.interface == *self.interface_index.address(), RegistryError::WrongAccount);

        Ok(())
    }
}

/// Without a version, takes the implementation off the interface's list. With one, clears that
/// version's approved bit whether or not the list holds the implementation, so a stale bit is
/// clearable (F10).
pub fn unapprove(ctx: &mut Context<Unapprove>, version: Option<VersionArgs>) -> Result<()> {
    let Unapprove { interface_index, implementation_index, recipient, .. } = &mut ctx.accounts;
    let Some(version) = version else {
        return index::remove_approved(interface_index, recipient, implementation_index.address());
    };

    let mut implementation = ImplementationIndex::load_mut(*implementation_index.account())?;
    index::live_entry_mut(&mut implementation, &version.semver())?.approved = PodBool::from(false);

    Ok(())
}
