use anchor_lang::prelude::*;
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer as PdaSigner};
use pinocchio::instruction::{InstructionAccount, InstructionView};
use sdp_intents_bunker_text::{WALLET_LOOKUP_DISCRIMINATOR, WALLET_LOOKUP_LEN};
use sdp_intents_inner_intent::REGISTRY;
use sdp_intents_spec::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use sdp_intents_spec::LABEL_BUNKER_VAULT;

use crate::admin::admits;
use crate::state::{Bunker, WalletLookupV1, BUNKER_SEED, VAULT_SEED, WALLET_LOOKUP_SEED};
use crate::BunkerError;

/// The admin authority adds vault `index` (`bunker/vault.add`): it creates the new vault's wallet
/// lookup and labels the new vault `Vault <index>` in its own book through the registry. A vault
/// needs no account of its own, so these two are what make it usable. A vault whose lookup exists
/// is refused. The authority pays both rents. No authority, scope or existing book changes, so no
/// unexecuted text stops.
///
/// The bunker creates the lookup itself, not by Anchor's `init`: an `init` payer that is a PDA
/// signs by its seeds, and then the authority's signature would not be required.
#[derive(Accounts)]
// Anchor's exit hook binds the arguments and does not read them. The underscores keep that from a
// warning.
#[instruction(_vault_index: u8, _index: u8)]
pub struct AddVault {
    #[account(seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(mut, constraint = admits(&bunker, authority.address(), _vault_index) @ BunkerError::WrongAuthority)]
    pub authority: Signer,
    #[account(seeds = [VAULT_SEED, bunker.address().as_ref(), core::slice::from_ref(&_index)], bump)]
    pub new_vault: UncheckedAccount,
    #[account(mut, seeds = [WALLET_LOOKUP_SEED, new_vault.address().as_ref()], bump,
        constraint = new_lookup.owned_by(&anchor_lang::system_program::ID) && new_lookup.is_data_empty()
            @ BunkerError::VaultExists)]
    pub new_lookup: UncheckedAccount,
    #[account(mut, seeds = [LABELS_SEED, new_vault.address().as_ref(), OWN_BOOK_NAME_HASH.as_ref()], bump,
        seeds::program = REGISTRY)]
    pub new_book: UncheckedAccount,
    #[account(address = REGISTRY @ BunkerError::WrongAccount)]
    pub registry: UncheckedAccount,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone, Copy)]
pub struct AddVaultArgs {
    /// The vault that signs while the bunker has no config authority.
    pub vault_index: u8,
    /// The index of the new vault.
    pub index: u8,
}

impl AddVault {
    pub fn handler(ctx: &mut Context<Self>, args: &AddVaultArgs) -> Result<()> {
        ctx.accounts.create_lookup(args.index, ctx.bumps.new_lookup)?;

        ctx.accounts.label_vault(args.index)
    }

    /// The new vault's `WalletLookupV1`, with its discriminator.
    fn create_lookup(&self, index: u8, bump: u8) -> Result<()> {
        let lookup = WalletLookupV1::of_vault(*self.bunker.address(), index, bump);
        let data = [
            &WALLET_LOOKUP_DISCRIMINATOR[..],
            &[lookup.version],
            lookup.bunker.as_ref(),
            &[lookup.vault_index, lookup.bump],
            &lookup.reserved,
        ]
        .concat();
        let seeds: [&[u8]; 3] = [WALLET_LOOKUP_SEED, self.new_vault.address().as_ref(), &[bump]];

        let mut account = *self.new_lookup.account();
        anchor_lang::create_account_signed(self.authority.account(), &account, WALLET_LOOKUP_LEN, &crate::ID, &seeds)?;
        let mut stored = account.try_borrow_mut()?;
        stored.copy_from_slice(&data);

        Ok(())
    }

    /// The registry's `label_bunker_vault`, signed by the bunker. The registry derives the new vault
    /// and its book from the create key and the index, and accepts no other signer.
    fn label_vault(&self, index: u8) -> Result<()> {
        let create_key = self.bunker.create_key;
        let metas = [
            InstructionAccount::new(self.authority.address(), true, true),
            InstructionAccount::new(self.bunker.address(), false, true),
            InstructionAccount::new(self.new_vault.address(), false, false),
            InstructionAccount::new(self.new_book.address(), true, false),
            InstructionAccount::new(self.system_program.address(), false, false),
        ];
        let data = [&LABEL_BUNKER_VAULT[..], create_key.as_ref(), &[index]].concat();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data: &data };
        let accounts = [
            *self.authority.account(),
            *self.bunker.account(),
            *self.new_vault.account(),
            *self.new_book.account(),
            *self.system_program.account(),
        ];

        let bump = [self.bunker.bump];
        let seeds = [Seed::from(BUNKER_SEED), Seed::from(create_key.as_ref()), Seed::from(&bump)];
        invoke_signed_with_slice(&instruction, &accounts, &[PdaSigner::from(&seeds)])
    }
}
