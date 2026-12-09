use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer as PdaSigner};
use pinocchio::instruction::{InstructionAccount, InstructionView};
use sdp_intents_bunker_text::{
    bunker_open_text, owned_bunkers, owner_key_fixed_len, OwnerKeyHeaderV1, RecentSlot, OWNED_BUNKER_LEN,
};
use sdp_intents_inner_intent::{REGISTRY, SLOT_HASHES};
use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_spec::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use sdp_intents_spec::Address as SpecAddress;
use sdp_intents_spec::LABEL_BUNKER_VAULT;

use crate::owner_signature::{self, OwnerSignatureArgs, SigningOwner};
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
        ctx.accounts.verify_owner(&owner, args)?;

        let slot_hash = {
            let data = ctx.accounts.slot_hashes.account().try_borrow()?;
            RecentSlot::newest(&data).ok_or(BunkerError::BadData)?.hash
        };

        let address = *ctx.accounts.bunker.address();
        let create_key = *ctx.accounts.create_key.address();
        *ctx.accounts.bunker = BunkerV1::opened(&owner, create_key, &address, &slot_hash, ctx.bumps.bunker);

        *ctx.accounts.lookup = WalletLookupV1::of_vault(address, DEFAULT_VAULT_INDEX, ctx.bumps.lookup);
        ctx.accounts.list_bunker(&owner, ctx.bumps.owner_key)?;
        ctx.accounts.label_vault(&create_key, ctx.bumps.bunker)
    }

    /// The owner's signature of the open text. The seeds of the key account bind the kind and `owner`.
    fn verify_owner(&self, owner: &SigningOwner<'_>, args: &OpenArgs<'_>) -> Result<()> {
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

    /// Appends the bunker to the list of the owner's key account. The payer pays the rent of the
    /// growth. An ML-DSA-44 key account exists, because the signature check read it.
    fn list_bunker(&self, owner: &SigningOwner<'_>, bump: u8) -> Result<()> {
        let mut account = *self.owner_key.account();
        match (owner.kind, account.owned_by(&crate::ID)) {
            (_, true) => {}
            (OwnerKind::Ed25519, false) => {
                let kind = [owner.kind.get()];
                let seeds: [&[u8]; 4] = [OWNER_KEY_SEED, &kind, owner.address.as_ref(), &[bump]];
                let space = owner_key_fixed_len(owner.kind);
                anchor_lang::create_account_signed(self.payer.account(), &account, space, &crate::ID, &seeds)?;
                account.try_borrow_mut()?.copy_from_slice(&OwnerKeyHeaderV1::new(owner.kind.get()).to_bytes());
            }
            (OwnerKind::MlDsa44, false) => return Err(BunkerError::WrongKeyAccount.into()),
        }

        let listed_len = {
            let data = account.try_borrow()?;
            owned_bunkers(&data, owner.kind).map_err(|_| BunkerError::WrongKeyAccount)?;
            data.len()
        };
        let grown_len = listed_len.checked_add(OWNED_BUNKER_LEN).ok_or(BunkerError::WrongKeyAccount)?;
        anchor_lang::realloc_account(&mut account, grown_len, self.payer.account(), true)?;

        let mut data = account.try_borrow_mut()?;
        let entry = data.get_mut(listed_len..).ok_or(BunkerError::WrongKeyAccount)?;
        entry.copy_from_slice(self.bunker.address().as_ref());

        Ok(())
    }

    /// The registry's `label_bunker_vault`, signed by the bunker. The registry derives every account
    /// from the create key and the vault's index, and accepts no other signer.
    fn label_vault(&self, create_key: &Address, bump: u8) -> Result<()> {
        let metas = [
            InstructionAccount::new(self.payer.address(), true, true),
            InstructionAccount::new(self.bunker.address(), false, true),
            InstructionAccount::new(self.vault.address(), false, false),
            InstructionAccount::new(self.book.address(), true, false),
            InstructionAccount::new(self.system_program.address(), false, false),
        ];
        let data = [&LABEL_BUNKER_VAULT[..], create_key.as_ref(), &[DEFAULT_VAULT_INDEX]].concat();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data: &data };
        let accounts = [
            *self.payer.account(),
            *self.bunker.account(),
            *self.vault.account(),
            *self.book.account(),
            *self.system_program.account(),
        ];

        let bump = [bump];
        let seeds = [Seed::from(BUNKER_SEED), Seed::from(create_key.as_ref()), Seed::from(&bump)];
        invoke_signed_with_slice(&instruction, &accounts, &[PdaSigner::from(&seeds)])
    }
}
