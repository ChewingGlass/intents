use anchor_lang::prelude::*;
use pinocchio::cpi::{Seed, Signer as PdaSigner};
use pinocchio::sysvars::rent::Rent;
use pinocchio::sysvars::Sysvar;
use pinocchio_system::instructions::{CreateAccountAllowPrefund, Funding};
use sdp_intents_bunker_text::{BUNKER_SEED, BUNKER_VAULT_SEED};
use sdp_intents_spec::labels::{VaultLabel, ENTRY_LEN, HEADER_LEN, KIND_LEN, LABELS_SEED, OWN_BOOK_NAME_HASH};

use crate::state::labels;

/// A new book holds the kind and the entry that `add_own_label` adds. Its creation funds that
/// length, so neither realloc transfers lamports.
const NEW_BOOK_LEN: usize = HEADER_LEN + KIND_LEN + ENTRY_LEN;

/// The bunker program, whose bunker PDA is the only signer that this instruction accepts.
pub const BUNKER_PROGRAM: Address = Address::new_from_array(sdp_intents_bunker_text::BUNKER_PROGRAM.0);

/// Labels a bunker's vault with its [`VaultLabel`], such as `Vault 0`, in the vault's own book, which
/// it creates when it is missing. The bunker's `open` calls it after it verifies the owner's signature
/// of the open text, so only the bunker PDA of the create key signs. The data holds only the create
/// key and the vault's index, so no caller chooses the label or the address.
#[derive(Accounts)]
// Anchor's exit hook binds the arguments and does not read them. The underscores keep that from a
// warning.
#[instruction(_create_key: Address, _vault_index: u8)]
pub struct LabelBunkerVault {
    #[account(mut)]
    pub payer: Signer,
    #[account(seeds = [BUNKER_SEED, _create_key.as_ref()], bump, seeds::program = BUNKER_PROGRAM)]
    pub bunker: Signer,
    #[account(seeds = [BUNKER_VAULT_SEED, bunker.address().as_ref(), core::slice::from_ref(&_vault_index)], bump,
        seeds::program = BUNKER_PROGRAM)]
    pub vault: UncheckedAccount,
    #[account(mut, seeds = [LABELS_SEED, vault.address().as_ref(), OWN_BOOK_NAME_HASH.as_ref()], bump)]
    pub book: UncheckedAccount,
    pub system_program: Program<System>,
}

/// The bunker that signs, and the index of its vault.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct LabelBunkerVaultArgs {
    pub create_key: Address,
    pub vault_index: u8,
}

pub fn label_bunker_vault(ctx: &mut Context<LabelBunkerVault>, args: &LabelBunkerVaultArgs) -> Result<()> {
    let accounts = &ctx.accounts;
    let vault = accounts.vault.address();

    if accounts.book.data_len() == 0 {
        let bump = [ctx.bumps.book];
        let seeds =
            [Seed::from(LABELS_SEED), Seed::from(vault.as_ref()), Seed::from(&OWN_BOOK_NAME_HASH), Seed::from(&bump)];
        let required = Rent::get()?.try_minimum_balance(NEW_BOOK_LEN)?;
        let lamports = required.saturating_sub(accounts.book.lamports());
        CreateAccountAllowPrefund {
            to: accounts.book.account(),
            space: u64::try_from(HEADER_LEN).map_err(|_| ProgramError::ArithmeticOverflow)?,
            owner: &crate::ID,
            funding: (lamports > 0).then_some(Funding { from: accounts.payer.account(), lamports }),
        }
        .invoke_signed(&[PdaSigner::from(&seeds)])?;
    }

    let mut view = *accounts.book.as_ref();
    labels::initialize(&mut view, vault, OWN_BOOK_NAME_HASH)?;

    labels::add_own_label(&mut view, accounts.payer.as_ref(), VaultLabel::of(args.vault_index).as_str())
}
