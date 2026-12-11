use anchor_lang::prelude::*;

use super::VersionArgs;
use crate::error::RegistryError;
use crate::state::index::{self, Index, IndexAccount};
use crate::state::organization::OrganizationV1;
use crate::state::wire::{PodBool, PodU64};

/// A change to an index by its update authority. `organization` is the index's own, which resolves
/// an authority of `Address::default()`. `replacement` is only for a deprecation.
#[derive(Accounts)]
pub struct UpdateIndex {
    #[account(
        constraint = organization.authorizes(&index.header()?.update_authority, authority.address())
            @ RegistryError::WrongAuthority
    )]
    pub authority: Signer,
    #[account(address = index.header()?.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(mut)]
    pub index: IndexAccount,
    pub replacement: Option<IndexAccount>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum IndexUpdate {
    /// The head moves only to a version that is published and not removed.
    SetHead(VersionArgs),
    SetUpdateAuthority(Address),
    /// Marks a document deprecated, or clears the mark.
    SetDeprecation(SetDeprecationArgs),
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct SetDeprecationArgs {
    pub deprecated: bool,
    pub end_of_life: u64,
}

impl UpdateIndex {
    /// A deprecation's replacement is an index of the same kind, and for an implementation, of the
    /// same interface. No other change takes a replacement.
    pub fn check_replacement(&self, update: &IndexUpdate) -> Result<()> {
        let Some(replacement) = &self.replacement else { return Ok(()) };

        match update {
            IndexUpdate::SetDeprecation(_) => {
                let same_kind = replacement.kind()? == self.index.kind()?;
                let same_interface = replacement.header()?.interface == self.index.header()?.interface;
                require!(replacement.address() != self.index.address(), RegistryError::WrongReplacement);
                require!(same_kind && same_interface, RegistryError::WrongReplacement);

                Ok(())
            }
            IndexUpdate::SetHead(_) | IndexUpdate::SetUpdateAuthority(_) => Err(RegistryError::WrongReplacement.into()),
        }
    }
}

pub fn update_index(ctx: &mut Context<UpdateIndex>, update: IndexUpdate) -> Result<()> {
    let mut view = *ctx.accounts.index.account();

    match update {
        IndexUpdate::SetHead(args) => {
            let version = args.semver();
            Index::parse(&index::load(&view)?)?.live_entry(&version)?;

            let mut header = index::header_mut(&mut view)?;
            header.has_head = PodBool::from(true);
            header.head = version;
        }
        IndexUpdate::SetUpdateAuthority(new_authority) => {
            index::header_mut(&mut view)?.update_authority = new_authority
        }
        IndexUpdate::SetDeprecation(args) => {
            let replaced_by = match (&ctx.accounts.replacement, args.deprecated) {
                (Some(replacement), true) => *replacement.address(),
                _ => Address::default(),
            };

            let mut header = index::header_mut(&mut view)?;
            header.deprecated = PodBool::from(args.deprecated);
            header.replaced_by = replaced_by;
            header.end_of_life = PodU64::from(if args.deprecated { args.end_of_life } else { 0 });
        }
    }

    Ok(())
}
