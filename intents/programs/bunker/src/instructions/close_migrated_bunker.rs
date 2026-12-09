use anchor_lang::prelude::*;
use anchor_lang::system_program::{self, Transfer};

use crate::legacy::{
    LegacyBunker, LegacyMigration, LegacyWalletLookup, LEGACY_BUNKER_SEED, LEGACY_LOOKUP_SEED, LEGACY_VAULT_SEED,
};
use crate::state::{Bunker, BUNKER_SEED, DEFAULT_VAULT_INDEX, VAULT_SEED};
use crate::BunkerError;

/// Moves the old vault's lamports to new vault 0, then closes the old bunker and its wallet lookup
/// with their rent to new vault 0. The old header must name the new bunker and record a token
/// sweep. The program cannot list the old vault's token accounts, so `devnet/migrate-bunkers.mjs`
/// checks that none remains before it sends this. A vault whose lookup does not exist passes the
/// empty account at its address.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_owner: Address)]
pub struct CloseMigratedBunker {
    #[account(mut, seeds = [LEGACY_BUNKER_SEED, _owner.as_ref()], bump, owner = crate::ID @ BunkerError::WrongAccount)]
    pub old_bunker: UncheckedAccount,
    #[account(mut, seeds = [LEGACY_VAULT_SEED, _owner.as_ref()], bump)]
    pub old_vault: UncheckedAccount,
    #[account(mut, seeds = [LEGACY_LOOKUP_SEED, old_vault.address().as_ref()], bump)]
    pub old_lookup: UncheckedAccount,
    #[account(seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    // allow-unsigned-write: the vault only gains the old accounts' lamports.
    #[account(mut, seeds = [VAULT_SEED, bunker.address().as_ref(), core::slice::from_ref(&DEFAULT_VAULT_INDEX)], bump)]
    pub vault: UncheckedAccount,
    pub system_program: Program<System>,
}

impl CloseMigratedBunker {
    pub fn handler(ctx: &mut Context<Self>, owner: &Address) -> Result<()> {
        let lookup = ctx.accounts.checked_lookup()?;

        let bump = [ctx.bumps.old_vault];
        let seeds: [&[u8]; 3] = [LEGACY_VAULT_SEED, owner.as_ref(), &bump];
        ctx.accounts.move_vault_lamports(&seeds)?;

        let accounts = &ctx.accounts;
        if lookup.is_some() {
            move_and_close(accounts.old_lookup.account(), accounts.vault.account())?;
        }

        move_and_close(accounts.old_bunker.account(), accounts.vault.account())
    }

    /// The old lookup, after a check that the old header names this bunker and a token sweep ran.
    fn checked_lookup(&self) -> Result<Option<LegacyWalletLookup>> {
        let data = self.old_bunker.account().try_borrow()?;
        let old = LegacyBunker::parse(self.old_bunker.address(), &data)?;
        require!(old.migration() == LegacyMigration::Swept(*self.bunker.address()), BunkerError::WrongMigration);

        self.old_lookup_of(&old)
    }

    /// The old lookup, or `None` when no account is at its address.
    fn old_lookup_of(&self, old: &LegacyBunker<'_>) -> Result<Option<LegacyWalletLookup>> {
        let lookup = self.old_lookup.account();
        if lookup.owned_by(&anchor_lang::system_program::ID) && lookup.data_len() == 0 && lookup.lamports() == 0 {
            return Ok(None);
        }

        require!(lookup.owned_by(&crate::ID), BunkerError::WrongAccount);
        let data = lookup.try_borrow()?;

        Ok(Some(LegacyWalletLookup::parse(old, lookup.address(), &data)?))
    }

    /// A system transfer of every lamport of the old vault, which signs with its old seeds.
    fn move_vault_lamports(&mut self, seeds: &[&[u8]; 3]) -> Result<()> {
        let lamports = self.old_vault.account().lamports();
        if lamports == 0 {
            return Ok(());
        }

        let signer = [seeds.as_slice()];
        let transfer = Transfer { from: self.old_vault.try_cpi_handle_mut()?, to: self.vault.try_cpi_handle_mut()? };
        system_program::transfer(CpiContext::new_with_signer(&system_program::ID, transfer, &signer), lamports)
    }
}

/// Moves every lamport of a program account to `recipient`, then closes the account.
fn move_and_close(account: &AccountView, recipient: &AccountView) -> Result<()> {
    let (mut account, mut recipient) = (*account, *recipient);
    require!(account.address() != recipient.address(), BunkerError::WrongAccount);

    let lamports = recipient.lamports().checked_add(account.lamports()).ok_or(ProgramError::ArithmeticOverflow)?;
    recipient.set_lamports(lamports);
    account.set_lamports(0);

    account.close()
}
