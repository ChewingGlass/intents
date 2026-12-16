use anchor_lang::prelude::*;
use intents_spec::registry::labels::LABELS_SEED;

use crate::error::RegistryError;
use crate::state::labels;

#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_args: RemoveLabelsArgs)]
pub struct RemoveLabels {
    /// Receives the rent of the entries that the list drops.
    #[account(mut)]
    pub recipient: UncheckedAccount,
    #[account(constraint = labels::authorizes(&owner, authority.address())? @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    /// The authority itself or an organization, so no one account type fits.
    pub owner: UncheckedAccount,
    /// Its size follows the entries, so no fixed-size account type fits.
    #[account(mut, seeds = [LABELS_SEED, owner.address().as_ref(), _args.name_hash.as_ref()], bump)]
    pub labels: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct RemoveLabelsArgs {
    pub name_hash: [u8; 32],
    pub addresses: Vec<[u8; 32]>,
}

pub fn remove_labels(ctx: &mut Context<RemoveLabels>, args: RemoveLabelsArgs) -> Result<()> {
    let accounts = &mut ctx.accounts;

    let mut view = *accounts.labels.as_ref();

    args.addresses.iter().try_for_each(|address| {
        labels::remove(&mut view, accounts.recipient.as_ref(), &intents_spec::Address(*address))
    })
}
