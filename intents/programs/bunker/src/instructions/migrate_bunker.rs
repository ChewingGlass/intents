//! The temporary migration of a bunker in the layout before create-key addresses. Only the
//! migration instructions read that layout (`crate::legacy`), and they go away once devnet holds no
//! old bunker.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{
    organization_name_hash, BunkerNonces, MessageAge, RecentSlot, ScopeEntry, ScopeMode, ScopeRule, ADMIN_ORGANIZATION,
    BUNKER_RESERVED_LEN, BUNKER_VERSION,
};
use sdp_intents_inner_intent::{REGISTRY, SLOT_HASHES};
use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_spec::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use sdp_intents_spec::registry::ORGANIZATION_SEED;

use crate::legacy::{record_migration, LegacyBunker, LegacyMigration, LEGACY_BUNKER_SEED};
use crate::new_bunker::{list_bunker, DefaultVaultLabel, ListedOwner};
use crate::state::{
    Bunker, BunkerV1, WalletLookupV1, BUNKER_SEED, DEFAULT_VAULT_INDEX, OWNER_KEY_SEED, VAULT_SEED, WALLET_LOOKUP_SEED,
};
use crate::BunkerError;

/// Creates a bunker at the address of a fresh create key for the owner of an old bunker, and records
/// it in the old header. The new bunker gets the old owner, kind, message age and entries, the admin
/// rules of the old mode (`LegacyScopeMode::migrated`), and fresh nonces from its own address. So no
/// text that the owner signed for the old bunker runs on the new one. Labels do not move.
///
/// Anyone can send it with a create key that signs, because the new bunker has the old owner. The
/// payer pays every new account, as in `open`.
#[derive(Accounts)]
// Anchor's exit hook binds the arguments and does not read them. The underscores keep that from a
// warning.
#[instruction(_owner: Address, _kind: u8)]
pub struct MigrateBunker {
    #[account(mut)]
    pub payer: Signer,
    pub create_key: Signer,
    #[account(init, payer = payer, seeds = [BUNKER_SEED, create_key.address().as_ref()], bump)]
    pub bunker: Bunker,
    pub system_program: Program<System>,
    #[account(address = SLOT_HASHES @ BunkerError::WrongAccount)]
    pub slot_hashes: UncheckedAccount,
    #[account(seeds = [VAULT_SEED, bunker.address().as_ref(), core::slice::from_ref(&DEFAULT_VAULT_INDEX)], bump)]
    pub vault: UncheckedAccount,
    #[account(mut, seeds = [LABELS_SEED, vault.address().as_ref(), OWN_BOOK_NAME_HASH.as_ref()], bump,
        seeds::program = REGISTRY)]
    pub book: UncheckedAccount,
    #[account(address = REGISTRY @ BunkerError::WrongAccount)]
    pub registry: UncheckedAccount,
    // allow-unsigned-write: the migration only appends the new bunker of the same owner.
    #[account(mut, seeds = [OWNER_KEY_SEED, core::slice::from_ref(&_kind), _owner.as_ref()], bump,
        constraint = owner_key.owned_by(&crate::ID) || owner_key.owned_by(&anchor_lang::system_program::ID)
            @ BunkerError::WrongKeyAccount)]
    pub owner_key: UncheckedAccount,
    #[account(init, payer = payer, seeds = [WALLET_LOOKUP_SEED, vault.address().as_ref()], bump)]
    pub lookup: Account<WalletLookupV1>,
    // allow-unsigned-write: the migration writes only the new bunker's address into the old header.
    #[account(mut, seeds = [LEGACY_BUNKER_SEED, _owner.as_ref()], bump,
        owner = crate::ID @ BunkerError::WrongAccount)]
    pub old_bunker: UncheckedAccount,
}

/// The owner and the kind that the old bunker records. They derive the old bunker and the owner's
/// key account, and the handler compares them with the old header.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct MigrateBunkerArgs {
    pub owner: Address,
    pub kind: u8,
}

/// The values that the new bunker takes from the old one.
struct Carried {
    owner: Address,
    kind: OwnerKind,
    scope_mode: ScopeMode,
    maximum: MessageAge,
    entries: Vec<ScopeEntry>,
}

impl MigrateBunker {
    pub fn handler(ctx: &mut Context<Self>, args: &MigrateBunkerArgs) -> Result<()> {
        let carried = ctx.accounts.carried(args)?;
        let slot_hash = {
            let data = ctx.accounts.slot_hashes.account().try_borrow()?;
            RecentSlot::newest(&data).ok_or(BunkerError::BadData)?.hash
        };

        let address = *ctx.accounts.bunker.address();
        let create_key = *ctx.accounts.create_key.address();
        ctx.accounts.write_bunker(&carried, &create_key, &slot_hash, ctx.bumps.bunker)?;
        *ctx.accounts.lookup = WalletLookupV1::of_vault(address, DEFAULT_VAULT_INDEX, ctx.bumps.lookup);

        let accounts = &ctx.accounts;
        let listed = ListedOwner { address: &carried.owner, kind: carried.kind, key_bump: ctx.bumps.owner_key };
        list_bunker(accounts.payer.account(), accounts.owner_key.account(), &listed, &address)?;
        let label = DefaultVaultLabel {
            payer: accounts.payer.account(),
            bunker: accounts.bunker.account(),
            vault: accounts.vault.account(),
            book: accounts.book.account(),
            system_program: accounts.system_program.account(),
        };
        label.invoke(&create_key, ctx.bumps.bunker)?;

        let mut old = *accounts.old_bunker.account();
        let old_address = *old.address();
        let mut data = old.try_borrow_mut()?;
        record_migration(&old_address, &mut data, LegacyMigration::Migrated(address))?;

        Ok(())
    }

    /// The old bunker's values, if the migration has not created a bunker for it yet.
    fn carried(&self, args: &MigrateBunkerArgs) -> Result<Carried> {
        let data = self.old_bunker.account().try_borrow()?;
        let old = LegacyBunker::parse(self.old_bunker.address(), &data)?;
        require!(old.owner() == args.owner && old.owner_kind().get() == args.kind, BunkerError::WrongAccount);
        require!(old.migration() == LegacyMigration::NotMigrated, BunkerError::WrongMigration);

        Ok(Carried {
            owner: old.owner(),
            kind: old.owner_kind(),
            scope_mode: old.scope_mode().migrated().mode,
            maximum: old.maximum(),
            entries: migrated_entries(&old)?,
        })
    }

    /// Writes the header, then sizes the account for the entries and fills it in key order. The
    /// payer pays the rent of the entries.
    fn write_bunker(&mut self, carried: &Carried, create_key: &Address, slot_hash: &[u8; 32], bump: u8) -> Result<()> {
        let address = sdp_intents_spec::Address(self.bunker.address().to_bytes());
        let nonces = BunkerNonces::opened(&address, slot_hash);
        *self.bunker = BunkerV1 {
            owner: carried.owner,
            version: BUNKER_VERSION,
            owner_kind: carried.kind.get(),
            epoch: nonces.epoch,
            lanes: nonces.lanes,
            bump,
            scope_mode: carried.scope_mode.get(),
            max_message_age: carried.maximum.into(),
            create_key: *create_key,
            reserved: [0; BUNKER_RESERVED_LEN],
        };

        let capacity = u32::try_from(carried.entries.len()).map_err(|_| BunkerError::ScopeEntryConflict)?;
        self.bunker.resize_to_capacity(capacity)?;
        self.bunker.top_up(self.payer.account())?;
        for entry in &carried.entries {
            self.bunker.try_push(*entry)?;
        }

        Ok(())
    }
}

/// The old entries and the admin entries of the old mode, sorted by key, each once.
fn migrated_entries(old: &LegacyBunker<'_>) -> Result<Vec<ScopeEntry>> {
    let rules = old.scope_mode().migrated().admin_rules;
    if rules.is_empty() {
        return Ok(old.entries().to_vec());
    }

    let (publisher, _) =
        anchor_lang::find_program_address(&[ORGANIZATION_SEED, &organization_name_hash(ADMIN_ORGANIZATION)], &REGISTRY);
    let publisher = sdp_intents_spec::Address(publisher.to_bytes());
    let admin = rules
        .iter()
        .map(|name| ScopeRule::parse(name).and_then(|rule| ScopeEntry::new(&rule, &publisher)))
        .collect::<core::result::Result<Vec<_>, _>>()
        .map_err(|_| BunkerError::BadScopeName)?;

    let mut entries = [old.entries(), admin.as_slice()].concat();
    entries.sort_by_key(|entry| entry.key);
    entries.dedup_by_key(|entry| entry.key);

    Ok(entries)
}
