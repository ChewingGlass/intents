use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{bunker_open_text, RecentSlot};
use sdp_intents_inner_intent::{REGISTRY, SLOT_HASHES};
use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_spec::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use sdp_intents_spec::Address as SpecAddress;

use crate::new_bunker::{list_bunker, DefaultVaultLabel, ListedOwner};
use crate::owner_signature::{self, OwnerApproved, OwnerSignatureArgs, SigningOwner};
use crate::scope_entries::{self, DEFAULT_SCOPE_CAPACITY};
use crate::state::{
    Bunker, BunkerV1, WalletLookupV1, BUNKER_SEED, DEFAULT_VAULT_INDEX, OWNER_KEY_SEED, VAULT_SEED, WALLET_LOOKUP_SEED,
};
use crate::{BunkerError, CLUSTER};

/// Opens a bunker at the address of a fresh create key, which signs. The owner signs the open text
/// (`bunker_open_text`), which names the bunker and vault 0. So no one opens a bunker for an owner,
/// or lists one in the owner's key account, without the owner. The payer can be another account,
/// such as a relayer that pays the rent. Vault 0 gains its label `Vault 0` in its own book, so the
/// owner's first text can name it, and its wallet lookup.
///
/// The bunker has no state yet, so the kind in the args selects the scheme. An Ed25519 owner signs
/// with the key in `owner`. An ML-DSA-44 owner signs with the complete key account that `owner`
/// names, which holds the key whose SHA-256 is `owner`. The open appends the bunker to the list of
/// the owner's key account, and the first open of an Ed25519 owner creates that account.
#[derive(Accounts)]
// Anchor's exit hook binds the arguments and does not read them. The underscores keep that from a
// warning.
#[instruction(_owner: Address, _kind: u8)]
pub struct Open {
    #[account(mut)]
    pub payer: Signer,
    pub create_key: Signer,
    #[account(init, payer = payer, space = Bunker::space_for(DEFAULT_SCOPE_CAPACITY),
        seeds = [BUNKER_SEED, create_key.address().as_ref()], bump)]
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
    // allow-unsigned-write: the open only appends the bunker, after the owner's signature.
    #[account(mut, seeds = [OWNER_KEY_SEED, core::slice::from_ref(&_kind), _owner.as_ref()], bump,
        constraint = owner_key.owned_by(&crate::ID) || owner_key.owned_by(&anchor_lang::system_program::ID)
            @ BunkerError::WrongKeyAccount)]
    pub owner_key: UncheckedAccount,
    #[account(init, payer = payer, seeds = [WALLET_LOOKUP_SEED, vault.address().as_ref()], bump)]
    pub lookup: Account<WalletLookupV1>,
}

/// `kind` is the owner's kind. `owner` is the Ed25519 key, or the SHA-256 of a stored key.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct OpenArgs<'a> {
    pub owner: Address,
    pub kind: u8,
    /// The off-chain message header around the open text, or empty for the raw text.
    pub envelope: Vec<u8>,
    pub signature: OwnerSignatureArgs<'a>,
}

impl Open {
    pub fn handler(ctx: &mut Context<Self>, args: &OpenArgs<'_>) -> Result<()> {
        let kind = OwnerKind::try_from(args.kind).map_err(|_| BunkerError::UnknownOwnerKind)?;
        let owner = SigningOwner { address: &args.owner, kind };
        let approved = ctx.accounts.verify_owner(&owner, args)?;

        let slot_hash = {
            let data = ctx.accounts.slot_hashes.account().try_borrow()?;
            RecentSlot::newest(&data).ok_or(BunkerError::BadData)?.hash
        };

        let address = *ctx.accounts.bunker.address();
        let create_key = *ctx.accounts.create_key.address();
        *ctx.accounts.bunker = BunkerV1::opened(&owner, create_key, &address, &slot_hash, ctx.bumps.bunker, &approved);
        for entry in scope_entries::initial()? {
            ctx.accounts.bunker.try_push(entry)?;
        }

        *ctx.accounts.lookup = WalletLookupV1::of_vault(address, DEFAULT_VAULT_INDEX, ctx.bumps.lookup);
        let accounts = &ctx.accounts;
        let listed = ListedOwner { address: owner.address, kind: owner.kind, key_bump: ctx.bumps.owner_key };
        list_bunker(accounts.payer.account(), accounts.owner_key.account(), &listed, &address)?;

        let label = DefaultVaultLabel {
            payer: accounts.payer.account(),
            bunker: accounts.bunker.account(),
            vault: accounts.vault.account(),
            book: accounts.book.account(),
            system_program: accounts.system_program.account(),
        };
        label.invoke(&create_key, ctx.bumps.bunker)
    }

    /// The owner's signature of the open text. The seeds of the key account bind the kind and `owner`.
    fn verify_owner(&self, owner: &SigningOwner<'_>, args: &OpenArgs<'_>) -> Result<OwnerApproved> {
        let form = owner_signature::signed_form(&args.envelope)?;
        let bunker = SpecAddress(self.bunker.address().to_bytes());
        let vault = SpecAddress(self.vault.address().to_bytes());
        let text = bunker_open_text(CLUSTER, &bunker, &vault);
        let owner_key = match owner.kind {
            OwnerKind::Ed25519 => None,
            OwnerKind::MlDsa44 => Some(&self.owner_key),
        };

        owner_signature::verify_as(owner, owner_key, &form, &args.signature, &[text.as_bytes()])
    }
}
