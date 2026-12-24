use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;

use crate::error::RegistryError;
use crate::state::index::{self, InterfaceIndex};
use crate::state::organization::OrganizationV1;

/// The implementation index is only a key in the interface's list, so the approve authority can
/// unlist an implementation whose index no longer parses. The rent of the entry goes to `recipient`.
#[derive(Accounts)]
pub struct Unlist {
    #[account(address = interface_index.approve_authority(&organization) @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(address = interface_index.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(mut)]
    pub interface_index: InterfaceIndex,
    pub implementation_index: AddressOnly,
    #[account(mut)]
    pub recipient: AddressOnly,
}

/// Takes the implementation off the interface's list, so no version of it stays approved.
pub fn unlist(ctx: &mut Context<Unlist>) -> Result<()> {
    let Unlist { interface_index, implementation_index, recipient, .. } = &mut ctx.accounts;

    index::remove_approved(interface_index, recipient, implementation_index.address())
}
