use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{bunker_cancel_text, CancelScope};
use sdp_intents_spec::Address as SpecAddress;

use crate::owner_signature::{self, OwnerSignatureArgs};
use crate::state::{Bunker, BUNKER_SEED, OWNER_KEY_SEED, VAULT_SEED};
use crate::{BunkerError, CLUSTER};

/// Anyone can send the owner's signed cancel. It stops the texts that name the nonce it moves:
/// every text when it moves the epoch, or one lane's texts.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_vault_index: u8)]
pub struct Cancel {
    // allow-unsigned-write: the handler verifies the owner's signature of the cancel text.
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(seeds = [VAULT_SEED, bunker.address().as_ref(), core::slice::from_ref(&_vault_index)], bump)]
    pub vault: UncheckedAccount,
    /// The owner's key account, for a kind that stores its key. An Ed25519 owner passes the bunker
    /// program in its place.
    #[account(seeds = [OWNER_KEY_SEED, core::slice::from_ref(bunker.owner_kind_byte()), bunker.owner().as_ref()], bump,
        owner = crate::ID @ BunkerError::WrongKeyAccount)]
    pub owner_key: Option<UncheckedAccount>,
}

/// `lane` is `None` for every text, or the lane whose texts stop.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct CancelArgs<'a> {
    /// The vault that the cancel text names. A cancel stops the texts of every vault of the bunker.
    pub vault_index: u8,
    pub lane: Option<u8>,
    /// The off-chain message header around the text, or empty for the raw text.
    pub envelope: Vec<u8>,
    pub signature: OwnerSignatureArgs<'a>,
}

impl Cancel {
    pub fn handler(ctx: &mut Context<Self>, args: &CancelArgs<'_>) -> Result<()> {
        let accounts = &mut ctx.accounts;
        let form = owner_signature::signed_form(&args.envelope)?;
        let scope = CancelScope::of(&accounts.bunker.nonces(), args.lane).map_err(|_| BunkerError::BadLane)?;
        let vault = SpecAddress(accounts.vault.address().to_bytes());
        let text = bunker_cancel_text(CLUSTER, &vault, &scope);
        owner_signature::verify(
            &accounts.bunker,
            accounts.owner_key.as_ref(),
            &form,
            &args.signature,
            &[text.as_bytes()],
        )?;
        let signed = args.signature.hash();

        match scope {
            CancelScope::All(nonce) => accounts.bunker.epoch = nonce.next(&signed),
            CancelScope::Lane(nonce) => accounts.bunker.set_lane(nonce.lane, nonce.next(&signed)),
        }

        Ok(())
    }
}
