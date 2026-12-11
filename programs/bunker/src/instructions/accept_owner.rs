use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{owned_bunkers, owner_key_fixed_len, OWNED_BUNKER_LEN};
use sdp_intents_owner_schemes::OwnerKind;

use crate::admin::cancel_unexecuted_texts;
use crate::new_bunker::{list_bunker, ListedOwner};
use crate::rotation::{ProposedOwner, ProvenOwner, StoredProposal};
use crate::signature_source::{self, OwnerSignatureSource};
use crate::state::{Bunker, BUNKER_SEED, OWNER_KEY_SEED};
use crate::BunkerError;

/// The proposed owner accepts the bunker (`propose_owner`). Anyone may send the call, and no vault
/// signs it. The proposal must be the one that the bunker stores, and it must not be expired. An
/// Ed25519 owner proves its key as a signer of the transaction. An ML-DSA-44 owner signs the accept
/// text, in the args or in the payer's signature buffer. The bunker then moves from the list of the
/// old owner's key account to the list of the new one's, and every unexecuted text is cancelled.
/// The payer pays the rent of the growth and gets back the rent of the shrink.
#[derive(Accounts)]
// Anchor's exit hook binds the arguments and does not read them. The underscores keep that from a
// warning.
#[instruction(_owner: Address, _owner_kind: u8)]
pub struct AcceptOwner {
    // allow-unsigned-write: the accept changes the bunker only after the proposed owner's proof.
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(mut)]
    pub payer: Signer,
    #[account(mut, seeds = [OWNER_KEY_SEED, core::slice::from_ref(bunker.owner_kind_byte()), bunker.owner().as_ref()], bump,
        owner = crate::ID @ BunkerError::WrongKeyAccount)]
    pub previous_owner_key: UncheckedAccount,
    #[account(mut, seeds = [OWNER_KEY_SEED, core::slice::from_ref(&_owner_kind), _owner.as_ref()], bump,
        constraint = owner_key.owned_by(&crate::ID) || owner_key.owned_by(&anchor_lang::system_program::ID)
            @ BunkerError::WrongKeyAccount)]
    pub owner_key: UncheckedAccount,
    pub system_program: Program<System>,
    /// An Ed25519 owner, which signs. An ML-DSA-44 owner passes the bunker program in its place.
    pub new_owner: Option<Signer>,
    /// The payer's signature buffer, when the args take the accept text's signature from it.
    /// Otherwise the bunker program in its place.
    #[account(mut, owner = crate::ID @ BunkerError::WrongSignatureBuffer)]
    pub signature_buffer: Option<UncheckedAccount>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct AcceptOwnerArgs<'a> {
    /// The owner, its kind and the expiry that the proposal names.
    pub owner: Address,
    pub owner_kind: u8,
    pub expires_at: u64,
    /// The ML-DSA-44 owner's signature of the accept text. An Ed25519 owner sends `None`.
    pub signature: Option<OwnerSignatureSource<'a>>,
}

impl AcceptOwner {
    pub fn handler(ctx: &mut Context<Self>, args: &AcceptOwnerArgs<'_>) -> Result<()> {
        let kind = OwnerKind::try_from(args.owner_kind).map_err(|_| BunkerError::UnknownOwnerKind)?;
        let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| BunkerError::ProposalExpiry)?;
        let accounts = &mut ctx.accounts;
        let proposed = ProposedOwner::new(args.owner, kind, args.expires_at);
        let proposal = StoredProposal::read(&accounts.bunker, accounts.bunker.address(), proposed, now)?;
        let owner = accounts.prove(&proposal, args.signature.as_ref())?;
        let previous_kind = accounts.bunker.owner_kind()?;

        // The shrink moves lamports directly, and a CPI after a direct move fails the runtime's
        // balance check. So the list's CPIs run first.
        let listed = ListedOwner { address: owner.address(), kind: owner.kind(), key_bump: ctx.bumps.owner_key };
        let bunker = *accounts.bunker.address();
        list_bunker(accounts.payer.account(), accounts.owner_key.account(), &listed, &bunker)?;
        accounts.unlist(previous_kind)?;
        accounts.bunker.accept_owner(&owner);
        cancel_unexecuted_texts(&mut accounts.bunker, proposal.commitment());

        match &accounts.signature_buffer {
            Some(buffer) => signature_source::close(buffer.account(), accounts.payer.account()),
            None => Ok(()),
        }
    }

    /// The new owner's proof: its signature of the transaction, or its signature of the accept text.
    fn prove(&self, proposal: &StoredProposal, signature: Option<&OwnerSignatureSource<'_>>) -> Result<ProvenOwner> {
        match (&self.new_owner, signature) {
            (Some(signer), None) => {
                // The handler closes a named buffer to the payer, so only a checked one may be named.
                require!(self.signature_buffer.is_none(), BunkerError::WrongSignatureBuffer);

                ProvenOwner::signed(proposal, signer)
            }
            (None, Some(source)) => {
                let buffer = self.signature_buffer.as_ref().map(UncheckedAccount::account);
                let buffer_data = buffer.map(AccountView::try_borrow).transpose()?;
                let payer = Some(self.payer.account());
                let signature =
                    signature_source::owner_signature(source, buffer_data.as_deref(), self.bunker.address(), payer)?;

                ProvenOwner::by_text(proposal, self.bunker.address(), &self.owner_key, &signature)
            }
            (Some(_), Some(_)) | (None, None) => Err(BunkerError::NewOwnerUnproven.into()),
        }
    }

    /// Removes the bunker from the list of the old owner's key account. The last entry takes its
    /// place, and the payer gets back the rent of the shrink.
    fn unlist(&mut self, previous_kind: OwnerKind) -> Result<()> {
        let mut account = *self.previous_owner_key.account();
        let shrunk_len = {
            let mut data = account.try_borrow_mut()?;
            let fixed = owner_key_fixed_len(previous_kind);
            let listed = owned_bunkers(&data, previous_kind).map_err(|_| BunkerError::WrongKeyAccount)?;
            let at = listed.iter().position(|bunker| bunker.0 == self.bunker.address().to_bytes());
            let last = listed.len().checked_sub(1);
            let (Some(at), Some(last)) = (at, last) else { return Err(BunkerError::WrongKeyAccount.into()) };

            let entry = |index: usize| {
                let start = index.checked_mul(OWNED_BUNKER_LEN).and_then(|offset| offset.checked_add(fixed));
                start.and_then(|start| Some(start..start.checked_add(OWNED_BUNKER_LEN)?))
            };
            let (Some(removed), Some(moved)) = (entry(at), entry(last)) else {
                return Err(BunkerError::WrongKeyAccount.into());
            };
            data.copy_within(moved.clone(), removed.start);

            moved.start
        };

        anchor_lang::realloc_account(&mut account, shrunk_len, self.payer.account(), false)
    }
}
