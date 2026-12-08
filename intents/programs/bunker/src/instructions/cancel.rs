use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{bunker_cancel_text, CancelScope};
use sdp_intents_spec::Address as SpecAddress;

use crate::state::{Bunker, BUNKER_SEED, VAULT_SEED};
use crate::{BunkerError, CLUSTER};

/// Anyone can send the owner's signed cancel. It stops the texts that name the nonce it moves:
/// every text when it moves the epoch, or one lane's texts.
#[derive(Accounts)]
pub struct Cancel {
    // allow-unsigned-write: the handler verifies the owner's signature of the cancel text.
    #[account(mut, seeds = [BUNKER_SEED, bunker.owner.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(seeds = [VAULT_SEED, bunker.owner.as_ref()], bump = bunker.vault_bump)]
    pub vault: UncheckedAccount,
}

/// `lane` is `None` for every text, or the lane whose texts stop.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct CancelArgs {
    pub lane: Option<u8>,
    pub signature: [u8; 64],
}

impl Cancel {
    pub fn handler(ctx: &mut Context<Self>, args: &CancelArgs) -> Result<()> {
        let accounts = &mut ctx.accounts;
        let scope = CancelScope::of(&accounts.bunker.nonces(), args.lane).map_err(|_| BunkerError::BadLane)?;
        let vault = SpecAddress(accounts.vault.address().to_bytes());
        let text = bunker_cancel_text(CLUSTER, &vault, &scope);
        brine_ed25519::verify_strict(&accounts.bunker.owner, &args.signature, &[text.as_bytes()])
            .map_err(|_| BunkerError::WrongSignature)?;

        match scope {
            CancelScope::All(nonce) => accounts.bunker.epoch = nonce.next(&args.signature),
            CancelScope::Lane(nonce) => accounts.bunker.set_lane(nonce.lane, nonce.next(&args.signature)),
        }

        Ok(())
    }
}
