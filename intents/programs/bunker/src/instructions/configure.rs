use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{bunker_settings_text, MessageAge};
use sdp_intents_spec::Address as SpecAddress;

use crate::owner_signature::{self, OwnerSignatureArgs};
use crate::state::{Bunker, WalletLookupV1, BUNKER_SEED, OWNER_KEY_SEED, VAULT_SEED, WALLET_LOOKUP_SEED};
use crate::{policy, BunkerError, CLUSTER};

#[derive(Accounts)]
pub struct Configure {
    // allow-unsigned-write: the owner signs the new policy and the epoch's nonce.
    #[account(mut, seeds = [BUNKER_SEED, bunker.owner.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(seeds = [VAULT_SEED, bunker.owner.as_ref()], bump = bunker.vault_bump)]
    pub vault: UncheckedAccount,
    // allow-unsigned-write: the handler verifies the controlling owner's text signature.
    #[account(mut, seeds = [WALLET_LOOKUP_SEED, vault.address().as_ref()], bump = lookup.bump,
        constraint = lookup.owner == bunker.owner @ BunkerError::WrongAccount,
        constraint = lookup.version == 1 && lookup.reserved == [0; 2] @ BunkerError::BadData)]
    pub lookup: Account<WalletLookupV1>,
    /// The owner's key account, for a kind that stores its key. An Ed25519 owner passes the bunker
    /// program in its place.
    #[account(seeds = [OWNER_KEY_SEED, core::slice::from_ref(&bunker.owner_kind), bunker.owner.as_ref()], bump,
        owner = crate::ID @ BunkerError::WrongKeyAccount)]
    pub owner_key: Option<UncheckedAccount>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ConfigureArgs<'a> {
    pub max_message_age_seconds: u32,
    pub issued_at: u64,
    pub expires_at: u64,
    /// The off-chain message header around the text, or empty for the raw text.
    pub envelope: Vec<u8>,
    pub signature: OwnerSignatureArgs<'a>,
}

impl Configure {
    pub fn handler(ctx: &mut Context<Self>, args: &ConfigureArgs<'_>) -> Result<()> {
        let accounts = &mut ctx.accounts;
        let form = owner_signature::signed_form(&args.envelope)?;
        let maximum = MessageAge::try_from(args.max_message_age_seconds).map_err(|_| BunkerError::InvalidWindow)?;
        let current = MessageAge::stored(u32::from_le_bytes(accounts.lookup.max_message_age_seconds));
        let window = policy::window(args.issued_at, args.expires_at, current)?;
        let nonce = accounts.bunker.nonces().epoch_nonce();
        let vault = SpecAddress(accounts.vault.address().to_bytes());
        let text = bunker_settings_text(CLUSTER, &vault, &nonce, maximum, window);
        owner_signature::verify(
            &accounts.bunker,
            accounts.owner_key.as_ref(),
            &form,
            &args.signature,
            &[text.as_bytes()],
        )?;
        accounts.bunker.epoch = nonce.next(&args.signature.hash());
        accounts.lookup.max_message_age_seconds = maximum.seconds().to_le_bytes();

        Ok(())
    }
}
