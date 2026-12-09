use anchor_lang::prelude::*;
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer as PdaSigner};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::fee::{associated_token_account, ASSOCIATED_TOKEN, TOKEN, TOKEN_2022};
use crate::legacy::{record_migration, LegacyMigration, LEGACY_BUNKER_SEED, LEGACY_VAULT_SEED};
use crate::state::{Bunker, BUNKER_SEED, DEFAULT_VAULT_INDEX, VAULT_SEED};
use crate::BunkerError;

const TOKEN_MINT: core::ops::Range<usize> = 0..32;
const TOKEN_OWNER: core::ops::Range<usize> = 32..64;
const TOKEN_AMOUNT: core::ops::Range<usize> = 64..72;
const TOKEN_ACCOUNT_LEN: usize = 165;
const MINT_DECIMALS: usize = 44;
const TRANSFER_CHECKED: u8 = 12;
const CLOSE_ACCOUNT: u8 = 9;
const CREATE_IDEMPOTENT: u8 = 1;

/// Moves the full balance of old vault token accounts to new vault 0, and closes them with their
/// rent to new vault 0. The old header must name the new bunker. It can run many times, one token
/// program at a time. Each remaining-account triple is a mint, an old token account, and new vault
/// 0's associated token account of the mint, which the payer creates when it is missing.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_owner: Address)]
pub struct MigrateVaultTokens {
    #[account(mut)]
    pub payer: Signer,
    // allow-unsigned-write: the sweep records only that it ran for the bunker that the header names.
    #[account(mut, seeds = [LEGACY_BUNKER_SEED, _owner.as_ref()], bump, owner = crate::ID @ BunkerError::WrongAccount)]
    pub old_bunker: UncheckedAccount,
    #[account(seeds = [LEGACY_VAULT_SEED, _owner.as_ref()], bump)]
    pub old_vault: UncheckedAccount,
    #[account(seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    // allow-unsigned-write: the vault only gains tokens and rent.
    #[account(mut, seeds = [VAULT_SEED, bunker.address().as_ref(), core::slice::from_ref(&DEFAULT_VAULT_INDEX)], bump)]
    pub vault: UncheckedAccount,
    #[account(constraint = *token_program.address() == TOKEN || *token_program.address() == TOKEN_2022
        @ BunkerError::WrongAccount)]
    pub token_program: UncheckedAccount,
    #[account(address = ASSOCIATED_TOKEN @ BunkerError::WrongAccount)]
    pub associated_token_program: UncheckedAccount,
    pub system_program: Program<System>,
}

/// One old token account and where its balance goes.
struct Sweep<'a> {
    mint: &'a AccountView,
    source: &'a AccountView,
    destination: &'a AccountView,
}

impl MigrateVaultTokens {
    pub fn handler(ctx: &mut Context<Self>, owner: &Address) -> Result<()> {
        let remaining = ctx.remaining_accounts();
        let accounts = &ctx.accounts;
        {
            let mut old = *accounts.old_bunker.account();
            let old_address = *old.address();
            let mut data = old.try_borrow_mut()?;
            record_migration(&old_address, &mut data, LegacyMigration::Swept(*accounts.bunker.address()))?;
        }

        let (triples, rest) = remaining.as_chunks::<3>();
        require!(rest.is_empty(), BunkerError::WrongAccount);

        let bump = [ctx.bumps.old_vault];
        let seeds = [Seed::from(LEGACY_VAULT_SEED), Seed::from(owner.as_ref()), Seed::from(&bump)];
        for [mint, source, destination] in triples {
            let sweep = Sweep { mint, source, destination };
            accounts.check(&sweep)?;
            accounts.create_destination(&sweep)?;
            accounts.move_balance(&sweep, PdaSigner::from(&seeds))?;
            accounts.close_source(&sweep, PdaSigner::from(&seeds))?;
        }

        Ok(())
    }

    /// The source is a token account of the old vault for the mint, and the destination is new
    /// vault 0's associated token account of the mint, under the same token program.
    fn check(&self, sweep: &Sweep<'_>) -> Result<()> {
        let program = self.token_program.address();
        require!(sweep.mint.owner() == program && sweep.source.owner() == program, BunkerError::WrongAccount);
        let destination = associated_token_account(self.vault.address(), sweep.mint.address(), program);
        require!(*sweep.destination.address() == destination, BunkerError::WrongAccount);

        let data = sweep.source.try_borrow()?;
        require!(data.len() >= TOKEN_ACCOUNT_LEN, BunkerError::BadData);
        require!(data.get(TOKEN_MINT) == Some(sweep.mint.address().as_ref()), BunkerError::WrongAccount);
        require!(data.get(TOKEN_OWNER) == Some(self.old_vault.address().as_ref()), BunkerError::WrongAccount);

        Ok(())
    }

    fn create_destination(&self, sweep: &Sweep<'_>) -> Result<()> {
        let metas = [
            InstructionAccount::new(self.payer.address(), true, true),
            InstructionAccount::new(sweep.destination.address(), true, false),
            InstructionAccount::new(self.vault.address(), false, false),
            InstructionAccount::new(sweep.mint.address(), false, false),
            InstructionAccount::new(self.system_program.address(), false, false),
            InstructionAccount::new(self.token_program.address(), false, false),
        ];
        let instruction =
            InstructionView { program_id: &ASSOCIATED_TOKEN, accounts: &metas, data: &[CREATE_IDEMPOTENT] };
        let accounts = [
            *self.payer.account(),
            *sweep.destination,
            *self.vault.account(),
            *sweep.mint,
            *self.system_program.account(),
            *self.token_program.account(),
        ];

        invoke_signed_with_slice(&instruction, &accounts, &[])
    }

    /// `transfer_checked` of the source's whole balance. A frozen account, a non-transferable mint
    /// or a mint whose transfer hook needs more accounts refuses here.
    fn move_balance(&self, sweep: &Sweep<'_>, signer: PdaSigner<'_, '_>) -> Result<()> {
        let amount = {
            let data = sweep.source.try_borrow()?;
            data.get(TOKEN_AMOUNT).and_then(|bytes| bytes.try_into().ok()).map(u64::from_le_bytes)
        };
        let decimals = sweep.mint.try_borrow()?.get(MINT_DECIMALS).copied();
        let (Some(amount), Some(decimals)) = (amount, decimals) else { return Err(BunkerError::BadData.into()) };
        if amount == 0 {
            return Ok(());
        }

        let metas = [
            InstructionAccount::new(sweep.source.address(), true, false),
            InstructionAccount::new(sweep.mint.address(), false, false),
            InstructionAccount::new(sweep.destination.address(), true, false),
            InstructionAccount::new(self.old_vault.address(), false, true),
        ];
        let data = [&[TRANSFER_CHECKED][..], &amount.to_le_bytes(), &[decimals]].concat();
        let instruction = InstructionView { program_id: self.token_program.address(), accounts: &metas, data: &data };
        let accounts = [*sweep.source, *sweep.mint, *sweep.destination, *self.old_vault.account()];

        invoke_signed_with_slice(&instruction, &accounts, &[signer])
    }

    /// Closes the empty source, with its rent to new vault 0.
    fn close_source(&self, sweep: &Sweep<'_>, signer: PdaSigner<'_, '_>) -> Result<()> {
        let metas = [
            InstructionAccount::new(sweep.source.address(), true, false),
            InstructionAccount::new(self.vault.address(), true, false),
            InstructionAccount::new(self.old_vault.address(), false, true),
        ];
        let instruction =
            InstructionView { program_id: self.token_program.address(), accounts: &metas, data: &[CLOSE_ACCOUNT] };
        let accounts = [*sweep.source, *self.vault.account(), *self.old_vault.account()];

        invoke_signed_with_slice(&instruction, &accounts, &[signer])
    }
}
