use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_bunker_text::{owned_bunkers, owner_key_fixed_len, OwnerKey, OwnerKeyHeaderV1, OWNED_BUNKER_LEN};
use sdp_intents_owner_schemes::{MlDsa44, OwnerKind};

use crate::admin::{admits, cancel_unexecuted_texts};
use crate::state::{Bunker, BUNKER_SEED, OWNER_KEY_SEED};
use crate::BunkerError;

/// The admin authority gives the bunker a new owner, in one step (`bunker/owner.set`). The bunker
/// moves from the list of the old owner's key account to the list of the new one's. The authority
/// pays the rent of the growth and gets back the rent of the shrink. An ML-DSA-44 owner needs its
/// complete key account. The first bunker of an Ed25519 owner creates that owner's key account.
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
}

/// `owner` is the Ed25519 key, or the SHA-256 of a stored key. `owner_kind` is its kind.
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
        let previous_kind = accounts.bunker.owner_kind()?;
        require!(args.owner != *accounts.bunker.owner() || kind != previous_kind, BunkerError::NoOwnerChange);

        // The shrink moves lamports directly, and a CPI after a direct move fails the runtime's
        // balance check. So the list's CPIs run first.
        accounts.list(kind, &args.owner, ctx.bumps.owner_key)?;
        accounts.unlist(previous_kind)?;
        accounts.bunker.set_owner(args.owner, kind, &approved);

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

    /// Appends the bunker to the list of the new owner's key account. The authority pays the rent.
    fn list(&mut self, kind: OwnerKind, owner: &Address, bump: u8) -> Result<()> {
        let mut account = *self.owner_key.account();
        match (kind, account.owned_by(&crate::ID)) {
            (OwnerKind::MlDsa44, true) => {
                let data = account.try_borrow()?;
                OwnerKey::<MlDsa44>::parse(&data).map_err(|_| BunkerError::WrongKeyAccount)?;
            }
            (OwnerKind::Ed25519, true) => {}
            (OwnerKind::Ed25519, false) => {
                let kind_byte = [kind.get()];
                let seeds: [&[u8]; 4] = [OWNER_KEY_SEED, &kind_byte, owner.as_ref(), &[bump]];
                let space = owner_key_fixed_len(kind);
                anchor_lang::create_account_signed(self.authority.account(), &account, space, &crate::ID, &seeds)?;
                account.try_borrow_mut()?.copy_from_slice(&OwnerKeyHeaderV1::new(kind.get()).to_bytes());
            }
            (OwnerKind::MlDsa44, false) => return Err(BunkerError::WrongKeyAccount.into()),
        }

        let listed_len = {
            let data = account.try_borrow()?;
            owned_bunkers(&data, kind).map_err(|_| BunkerError::WrongKeyAccount)?;
            data.len()
        };
        let grown_len = listed_len.checked_add(OWNED_BUNKER_LEN).ok_or(BunkerError::WrongKeyAccount)?;
        anchor_lang::realloc_account(&mut account, grown_len, self.authority.account(), true)?;

        let mut data = account.try_borrow_mut()?;
        let entry = data.get_mut(listed_len..).ok_or(BunkerError::WrongKeyAccount)?;
        entry.copy_from_slice(self.bunker.address().as_ref());

        Ok(())
    }
}
