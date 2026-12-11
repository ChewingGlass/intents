use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_bunker_text::proposal_expiry_in_bounds;
use sdp_intents_owner_schemes::OwnerKind;

use crate::admin::{admits, cancel_unexecuted_texts};
use crate::rotation::{ProposalCommitment, ProposedOwner};
use crate::state::{Bunker, BUNKER_SEED};
use crate::BunkerError;

/// The admin authority proposes a new owner (`bunker/owner.propose`). The bunker stores only the
/// proposal's commitment, and lists nothing. The new owner then accepts with its own proof
/// (`accept_owner`). A new proposal replaces the old one.
#[derive(Accounts)]
pub struct ProposeOwner {
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    /// The handler admits it (`admin::admits`), because the writer needs the witness.
    pub authority: Signer,
}

/// `owner` is the Ed25519 key, or the SHA-256 of a stored key, and `owner_kind` is its kind.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone, Copy)]
pub struct ProposeOwnerArgs {
    /// The vault that signs while the bunker has no config authority.
    pub vault_index: u8,
    pub owner: Address,
    pub owner_kind: u8,
    /// The Unix time at which the proposal stops, at most seven days after the call.
    pub expires_at: u64,
}

impl ProposeOwner {
    pub fn handler(ctx: &mut Context<Self>, args: &ProposeOwnerArgs) -> Result<()> {
        let kind = OwnerKind::try_from(args.owner_kind).map_err(|_| BunkerError::UnknownOwnerKind)?;
        let bunker = &mut ctx.accounts.bunker;
        let approved = admits(bunker, &ctx.accounts.authority, args.vault_index)?;
        require!(args.owner != *bunker.owner() || kind != bunker.owner_kind()?, BunkerError::NoOwnerChange);

        let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| BunkerError::ProposalExpiry)?;
        require!(proposal_expiry_in_bounds(now, args.expires_at), BunkerError::ProposalExpiry);

        // The commitment binds the epoch after this call, so the next admin call cancels it.
        cancel_unexecuted_texts(bunker, &crate::instruction::ProposeOwner { args: *args }.data());
        let proposed = ProposedOwner::new(args.owner, kind, args.expires_at);
        let commitment = ProposalCommitment::of(bunker.address(), &bunker.epoch, &proposed);
        bunker.propose_owner(&commitment, &approved);

        Ok(())
    }
}
