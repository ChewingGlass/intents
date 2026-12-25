use anchor_lang::prelude::*;

use super::VersionArgs;
use crate::error::RegistryError;
use crate::state::index::{release_up_to, unix_time, Index, IndexAccount};
use crate::state::organization::OrganizationV1;
use crate::state::wire::{PodBool, PodU64};

/// A change to an index by its update authority. `organization` is the index's own, which resolves
/// an authority of `Address::default()`. `replacement` is only for a deprecation.
#[derive(Accounts)]
pub struct UpdateIndex {
    #[account(address = index.update_authority(&organization) @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(address = index.organization @ RegistryError::WrongAccount)]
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
    /// same interface. The exclusive borrow of `index` already refuses the index itself. No other
    /// change takes a replacement.
    pub fn check_update(&self, update: &IndexUpdate) -> Result<()> {
        match (update, &self.replacement) {
            (IndexUpdate::SetHead(args), None) => Index::of(&self.index)?.live_entry(&args.semver()).map(drop),
            (IndexUpdate::SetDeprecation(_), Some(replacement)) => {
                let same_kind = replacement.kind()? == self.index.kind()?;
                let same_interface = replacement.interface == self.index.interface;
                require!(same_kind && same_interface, RegistryError::WrongReplacement);

                Ok(())
            }
            (IndexUpdate::SetDeprecation(_) | IndexUpdate::SetUpdateAuthority(_), None) => Ok(()),
            (IndexUpdate::SetHead(_) | IndexUpdate::SetUpdateAuthority(_), Some(_)) => {
                Err(RegistryError::WrongReplacement.into())
            }
        }
    }
}

pub fn update_index(ctx: &mut Context<UpdateIndex>, update: IndexUpdate) -> Result<()> {
    let UpdateIndex { index, replacement, .. } = &mut ctx.accounts;

    match update {
        IndexUpdate::SetHead(args) => {
            release_up_to(index, &args.semver(), unix_time(&Clock::get()?)?)?;
            index.has_head = PodBool::from(true);
            index.head = args.semver();
        }
        IndexUpdate::SetUpdateAuthority(new_authority) => index.update_authority = new_authority,
        IndexUpdate::SetDeprecation(args) => {
            let replaced_by = match (replacement, args.deprecated) {
                (Some(replacement), true) => *replacement.address(),
                _ => Address::default(),
            };

            index.deprecated = PodBool::from(args.deprecated);
            index.replaced_by = replaced_by;
            index.end_of_life = PodU64::from(if args.deprecated { args.end_of_life } else { 0 });
        }
    }

    Ok(())
}
