use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_bunker_text::{owned_bunkers, owner_key_fixed_len, OWNED_BUNKER_LEN};
use sdp_intents_owner_schemes::OwnerKind;

use crate::admin::{admits, cancel_unexecuted_texts, proven_owner};
use crate::new_bunker::{list_bunker, ListedOwner};
use crate::state::{Bunker, BUNKER_SEED, OWNER_KEY_SEED};
use crate::BunkerError;

/// The admin authority gives the bunker a new owner, in one step (`bunker/owner.set`). The new
/// owner signs the transaction, so no authority lists a bunker under a key without that key. An
/// ML-DSA-44 key cannot sign a transaction, so the new owner is an Ed25519 key. The bunker moves
/// from the list of the old owner's key account to the list of the new one's. The authority pays
/// the rent of the growth and gets back the rent of the shrink. The first bunker of an owner creates
/// that owner's key account.
#[derive(Accounts)]
// Anchor's exit hook binds the arguments and does not read them. The underscores keep that from a
// warning.
#[instruction(_vault_index: u8, _owner: Address, _owner_kind: u8)]
pub struct SetOwner {
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    /// The handler admits it (`admin::admits`), because the owner's writer needs the witness.
    #[account(mut)]
    pub authority: Signer,
    #[account(mut, seeds = [OWNER_KEY_SEED, core::slice::from_ref(bunker.owner_kind_byte()), bunker.owner().as_ref()], bump,
        owner = crate::ID @ BunkerError::WrongKeyAccount)]
    pub previous_owner_key: UncheckedAccount,
    #[account(mut, seeds = [OWNER_KEY_SEED, core::slice::from_ref(&_owner_kind), _owner.as_ref()], bump,
        constraint = owner_key.owned_by(&crate::ID) || owner_key.owned_by(&anchor_lang::system_program::ID)
            @ BunkerError::WrongKeyAccount)]
    pub owner_key: UncheckedAccount,
    pub system_program: Program<System>,
    #[account(constraint = new_owner.address() == &_owner @ BunkerError::NewOwnerUnproven)]
    pub new_owner: Signer,
}

/// `owner` is the new owner's Ed25519 key, and `owner_kind` is its kind.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone, Copy)]
pub struct SetOwnerArgs {
    /// The vault that signs while the bunker has no config authority.
    pub vault_index: u8,
    pub owner: Address,
    pub owner_kind: u8,
}

impl SetOwner {
    pub fn handler(ctx: &mut Context<Self>, args: &SetOwnerArgs) -> Result<()> {
        let kind = OwnerKind::try_from(args.owner_kind).map_err(|_| BunkerError::UnknownOwnerKind)?;
        let accounts = &mut ctx.accounts;
        let approved = admits(&accounts.bunker, &accounts.authority, args.vault_index)?;
        let owner = proven_owner(&accounts.new_owner, kind)?;
        let previous_kind = accounts.bunker.owner_kind()?;
        require!(owner.address() != accounts.bunker.owner() || kind != previous_kind, BunkerError::NoOwnerChange);

        // The shrink moves lamports directly, and a CPI after a direct move fails the runtime's
        // balance check. So the list's CPIs run first.
        let listed = ListedOwner { address: owner.address(), kind: owner.kind(), key_bump: ctx.bumps.owner_key };
        let bunker = *accounts.bunker.address();
        list_bunker(accounts.authority.account(), accounts.owner_key.account(), &listed, &bunker)?;
        accounts.unlist(previous_kind)?;
        accounts.bunker.set_owner(&owner, &approved);

        let data = crate::instruction::SetOwner { args: *args }.data();
        cancel_unexecuted_texts(&mut accounts.bunker, &data);

        Ok(())
    }

    /// Removes the bunker from the list of the old owner's key account. The last entry takes its
    /// place, and the authority gets back the rent of the shrink.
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

        anchor_lang::realloc_account(&mut account, shrunk_len, self.authority.account(), false)
    }
}
