use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;
use intents_spec::registry::labels::LABELS_SEED;

use crate::error::RegistryError;
use crate::state::labels::{self, LabelsAccount};

#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_args: RemoveLabelsArgs)]
pub struct RemoveLabels {
    /// Receives the rent of the entries that the list drops.
    #[account(mut)]
    pub recipient: AddressOnly,
    #[account(constraint = labels::authorizes(&owner, authority.address())? @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    // allow-account-check: the authority itself, which any program can own, or an organization
    pub owner: UncheckedAccount,
    #[account(mut, seeds = [LABELS_SEED, owner.address().as_ref(), _args.name_hash.as_ref()], bump)]
    pub labels: LabelsAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct RemoveLabelsArgs {
    pub name_hash: [u8; 32],
    pub addresses: Vec<[u8; 32]>,
}

pub fn remove_labels(ctx: &mut Context<RemoveLabels>, args: RemoveLabelsArgs) -> Result<()> {
    let RemoveLabels { labels, recipient, .. } = &mut ctx.accounts;

    args.addresses.iter().try_for_each(|address| labels::remove(labels, recipient, &intents_spec::Address(*address)))
}
