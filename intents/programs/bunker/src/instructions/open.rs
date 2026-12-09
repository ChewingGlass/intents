use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer as PdaSigner};
use pinocchio::instruction::{InstructionAccount, InstructionView};
use sdp_intents_bunker_text::{bunker_open_text, RecentSlot};
use sdp_intents_inner_intent::{REGISTRY, SLOT_HASHES};
use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_spec::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use sdp_intents_spec::Address as SpecAddress;
use sdp_intents_spec::LABEL_BUNKER_VAULT;

use crate::owner_signature::{self, OwnerSignatureArgs, SigningOwner};
use crate::state::{Bunker, BunkerV1, BUNKER_SEED, OWNER_KEY_SEED, VAULT_SEED};
use crate::{BunkerError, CLUSTER};

/// Opens the bunker of an owner that signed the open text (`bunker_open_text`). Each kind shares the
/// seed of `owner`, so without the signature anyone could open a bunker of the wrong kind at an
/// owner's address. The payer can be another account, such as a relayer that pays the rent. The
/// vault's book gains the vault as `my vault`, so the owner's first text can name it.
///
/// The bunker has no state yet, so the kind in the args selects the scheme. An Ed25519 owner signs
/// with the key in `owner`. An ML-DSA-44 owner signs with the complete key account that `owner`
/// names, which holds the key whose SHA-256 is `owner`.
#[derive(Accounts)]
// Anchor's exit hook binds the arguments and does not read them. The underscores keep that from a
// warning.
#[instruction(_owner: Address, _kind: u8)]
pub struct Open {
    #[account(mut)]
    pub payer: Signer,
    #[account(init, payer = payer, seeds = [BUNKER_SEED, _owner.as_ref()], bump)]
    pub bunker: Bunker,
    pub system_program: Program<System>,
    #[account(address = SLOT_HASHES @ BunkerError::WrongAccount)]
    pub slot_hashes: UncheckedAccount,
    #[account(seeds = [VAULT_SEED, _owner.as_ref()], bump)]
    pub vault: UncheckedAccount,
    #[account(mut, seeds = [LABELS_SEED, vault.address().as_ref(), OWN_BOOK_NAME_HASH.as_ref()], bump,
        seeds::program = REGISTRY)]
    pub book: UncheckedAccount,
    #[account(address = REGISTRY @ BunkerError::WrongAccount)]
    pub registry: UncheckedAccount,
    #[account(seeds = [OWNER_KEY_SEED, core::slice::from_ref(&_kind), _owner.as_ref()], bump,
        owner = crate::ID @ BunkerError::WrongKeyAccount)]
    pub owner_key: Option<UncheckedAccount>,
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
        ctx.accounts.verify_owner(&SigningOwner { address: &args.owner, kind }, args)?;

        let slot_hash = {
            let data = ctx.accounts.slot_hashes.account().try_borrow()?;
            RecentSlot::newest(&data).ok_or(BunkerError::BadData)?.hash
        };

        let address = *ctx.accounts.bunker.address();
        *ctx.accounts.bunker =
            BunkerV1::opened(args.owner, kind, &address, &slot_hash, ctx.bumps.bunker, ctx.bumps.vault);

        ctx.accounts.label_vault(&args.owner, ctx.bumps.bunker)
    }

    /// The owner's signature of the open text. The seeds of the key account bind the kind and `owner`.
    fn verify_owner(&self, owner: &SigningOwner<'_>, args: &OpenArgs<'_>) -> Result<()> {
        let form = owner_signature::signed_form(&args.envelope)?;
        let bunker = SpecAddress(self.bunker.address().to_bytes());
        let vault = SpecAddress(self.vault.address().to_bytes());
        let text = bunker_open_text(CLUSTER, &bunker, &vault);

        owner_signature::verify_as(owner, self.owner_key.as_ref(), &form, &args.signature, &[text.as_bytes()])
    }

    /// The registry's `label_bunker_vault`, signed by the bunker. The registry derives every account
    /// from `owner` and accepts no other signer.
    fn label_vault(&self, owner: &Address, bump: u8) -> Result<()> {
        let metas = [
            InstructionAccount::new(self.payer.address(), true, true),
            InstructionAccount::new(self.bunker.address(), false, true),
            InstructionAccount::new(self.vault.address(), false, false),
            InstructionAccount::new(self.book.address(), true, false),
            InstructionAccount::new(self.system_program.address(), false, false),
        ];
        let data = [&LABEL_BUNKER_VAULT[..], owner.as_ref()].concat();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data: &data };
        let accounts = [
            *self.payer.account(),
            *self.bunker.account(),
            *self.vault.account(),
            *self.book.account(),
            *self.system_program.account(),
        ];

        let bump = [bump];
        let seeds = [Seed::from(BUNKER_SEED), Seed::from(owner.as_ref()), Seed::from(&bump)];
        invoke_signed_with_slice(&instruction, &accounts, &[PdaSigner::from(&seeds)])
    }
}
