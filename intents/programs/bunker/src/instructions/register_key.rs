use anchor_lang::prelude::*;
use pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
use sdp_intents_bunker_text::{OwnerKeyHeaderV1, OwnerKeyLayout, OWNER_KEY_SEED};
use sdp_intents_owner_schemes::{MlDsa44, OwnerKind, StoredKeyScheme};

use crate::BunkerError;

/// Anyone can register any key, because only the key owner's signature uses it. One instruction
/// can grow an account by 10,240 bytes. So the first call creates the account with the key, and
/// each later call grows it. Each call prepares the part of the key that then fits, and the
/// account's length records the progress.
#[derive(Accounts)]
// Anchor's exit hook binds the arguments and does not read them. The underscores keep that from a
// warning.
#[instruction(_kind: u8, _key_hash: [u8; 32])]
pub struct RegisterKey {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut, seeds = [OWNER_KEY_SEED, core::slice::from_ref(&_kind), _key_hash.as_ref()], bump,
        constraint = owner_key.owned_by(&crate::ID) || owner_key.owned_by(&anchor_lang::system_program::ID)
            @ BunkerError::WrongKeyAccount)]
    pub owner_key: UncheckedAccount,
    pub system_program: Program<System>,
}

/// `key` is the public key on the first call, and empty on each later call. `key_hash` is the
/// SHA-256 of the key, which an owner of the kind records as `BunkerV2.owner`.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct RegisterKeyArgs<'a> {
    pub kind: u8,
    pub key_hash: [u8; 32],
    pub key: &'a [u8],
}

impl RegisterKey {
    pub fn handler(ctx: &mut Context<Self>, args: &RegisterKeyArgs<'_>) -> Result<()> {
        let kind = OwnerKind::try_from(args.kind).map_err(|_| BunkerError::UnknownOwnerKind)?;

        match kind {
            OwnerKind::Ed25519 => Err(BunkerError::UnknownOwnerKind.into()),
            OwnerKind::MlDsa44 => ctx.accounts.register::<MlDsa44>(args, ctx.bumps.owner_key),
        }
    }

    fn register<S: StoredKeyScheme>(&self, args: &RegisterKeyArgs<'_>, bump: u8) -> Result<()> {
        if self.owner_key.owned_by(&crate::ID) {
            require!(args.key.is_empty(), BunkerError::BadData);

            return self.grow::<S>();
        }

        self.create::<S>(args, bump)
    }

    fn create<S: StoredKeyScheme>(&self, args: &RegisterKeyArgs<'_>, bump: u8) -> Result<()> {
        require!(args.key.len() == S::PUBLIC_KEY_LEN, BunkerError::WrongKeyAccount);
        require!(solana_sha256_hasher::hashv(&[args.key]).to_bytes() == args.key_hash, BunkerError::WrongKeyAccount);

        let kind = [S::KIND];
        let seeds: [&[u8]; 4] = [OWNER_KEY_SEED, &kind, &args.key_hash, &[bump]];
        let space = OwnerKeyLayout::<S>::LEN.min(MAX_PERMITTED_DATA_INCREASE);
        anchor_lang::create_account_signed(self.payer.account(), self.owner_key.account(), space, &crate::ID, &seeds)?;

        let mut account = *self.owner_key.account();
        let mut data = account.try_borrow_mut()?;
        let (head, prepared) =
            data.split_at_mut_checked(OwnerKeyLayout::<S>::PREPARED_OFFSET).ok_or(BunkerError::WrongKeyAccount)?;
        let (header, key) = head.split_at_mut_checked(OwnerKeyHeaderV1::LEN).ok_or(BunkerError::WrongKeyAccount)?;
        header.copy_from_slice(&OwnerKeyHeaderV1::new(S::KIND).to_bytes());
        key.copy_from_slice(args.key);

        S::prepare(key, prepared, 0).map_err(|_| BunkerError::WrongKeyAccount.into())
    }

    /// A full account does not grow again.
    fn grow<S: StoredKeyScheme>(&self) -> Result<()> {
        let mut account = *self.owner_key.account();
        let filled_len = account.data_len();
        require!(filled_len < OwnerKeyLayout::<S>::LEN, BunkerError::WrongKeyAccount);

        let grown_len = OwnerKeyLayout::<S>::LEN.min(filled_len.saturating_add(MAX_PERMITTED_DATA_INCREASE));
        anchor_lang::realloc_account(&mut account, grown_len, self.payer.account(), true)?;

        let mut data = account.try_borrow_mut()?;
        let (head, prepared) =
            data.split_at_mut_checked(OwnerKeyLayout::<S>::PREPARED_OFFSET).ok_or(BunkerError::WrongKeyAccount)?;
        let (header, key) = head.split_at_checked(OwnerKeyHeaderV1::LEN).ok_or(BunkerError::WrongKeyAccount)?;
        require!(
            OwnerKeyHeaderV1::parse(header).map(|header| header.kind()) == Ok(S::KIND),
            BunkerError::WrongKeyAccount
        );
        let previous_len = filled_len.saturating_sub(OwnerKeyLayout::<S>::PREPARED_OFFSET);

        S::prepare(key, prepared, previous_len).map_err(|_| BunkerError::WrongKeyAccount.into())
    }
}
