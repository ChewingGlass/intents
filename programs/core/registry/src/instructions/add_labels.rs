use anchor_lang::prelude::*;
use intents_spec::registry::labels::{LabelsHeaderV1, HEADER_LEN, LABELS_SEED};

use crate::error::RegistryError;
use crate::state::labels::{self, LabelsAccount, LabelsOwner};
use crate::state::{spec_address, MaybeCreated};

/// The list is the PDA of `owner` and the name's hash. A user's book has the user as `owner` and the
/// hash of the empty name. An organization's list has the organization account as `owner`.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_args: ChangeLabelsArgs)]
pub struct AddLabels {
    #[account(mut)]
    pub payer: Signer,
    #[account(constraint = labels::authorizes(&owner, authority.address())? @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    pub owner: LabelsOwner,
    /// Created here when it is missing, because a list grows past any size that `init` fixes.
    #[account(mut, seeds = [LABELS_SEED, owner.address().as_ref(), _args.name_hash.as_ref()], bump)]
    pub labels: MaybeCreated<LabelsAccount>,
    pub system_program: Program<System>,
}

/// Three lists of one length: the addresses, their labels, and their kinds. Static recipes encode
/// each list as an input array in borsh.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ChangeLabelsArgs {
    pub name_hash: [u8; 32],
    pub addresses: Vec<[u8; 32]>,
    pub labels: Vec<String>,
    pub kinds: Vec<String>,
}

impl ChangeLabelsArgs {
    pub fn check_lengths(&self) -> Result<()> {
        require!(
            self.addresses.len() == self.labels.len() && self.addresses.len() == self.kinds.len(),
            RegistryError::UnevenLabels
        );

        Ok(())
    }
}

pub fn add_labels(ctx: &mut Context<AddLabels>, args: ChangeLabelsArgs) -> Result<()> {
    let AddLabels { payer, owner, labels: list, .. } = &mut ctx.accounts;
    let owner = owner.address();
    let seeds: [&[u8]; 4] = [LABELS_SEED, owner.as_ref(), &args.name_hash, &[ctx.bumps.labels]];
    let list = list.get_or_create(payer, HEADER_LEN, &seeds)?;
    **list = LabelsHeaderV1 {
        authority: spec_address(owner),
        owner: spec_address(owner),
        name_hash: args.name_hash,
        kind_count: list.kind_count,
    }
    .into();

    for ((address, label), kind) in args.addresses.iter().zip(&args.labels).zip(&args.kinds) {
        labels::add(list, payer, intents_spec::Address(*address), label, kind)?;
    }

    Ok(())
}
