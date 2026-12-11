//! What `open` writes beside the new bunker's own account: its place in the list of the owner's key
//! account, and vault 0's label in its own book. `accept_owner` lists the bunker with the same writer.

use anchor_lang::prelude::*;
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer as PdaSigner};
use pinocchio::instruction::{InstructionAccount, InstructionView};
use sdp_intents_bunker_text::{owned_bunkers, owner_key_fixed_len, OwnerKeyHeaderV1, OWNED_BUNKER_LEN};
use sdp_intents_inner_intent::REGISTRY;
use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_spec::LABEL_BUNKER_VAULT;

use crate::state::{BUNKER_SEED, DEFAULT_VAULT_INDEX, OWNER_KEY_SEED};
use crate::BunkerError;

/// The owner whose key account lists a bunker. The caller holds the owner's proof of control: the
/// signature of the open text, or the new owner's proof in `accept_owner` (`rotation::ProvenOwner`).
pub(crate) struct ListedOwner<'a> {
    pub(crate) address: &'a Address,
    pub(crate) kind: OwnerKind,
    /// The bump of the key account at `PDA["owner-key", kind, address]`.
    pub(crate) key_bump: u8,
}

/// Appends `bunker` to the list of the owner's key account. The payer pays the rent of the growth,
/// and of a header-only Ed25519 key account that does not exist yet. An ML-DSA-44 key account must
/// exist, because only `register_key` creates one.
pub(crate) fn list_bunker(
    payer: &AccountView,
    owner_key: &AccountView,
    owner: &ListedOwner<'_>,
    bunker: &Address,
) -> Result<()> {
    let mut account = *owner_key;
    match (owner.kind, account.owned_by(&crate::ID)) {
        (_, true) => {}
        (OwnerKind::Ed25519, false) => {
            let kind = [owner.kind.get()];
            let seeds: [&[u8]; 4] = [OWNER_KEY_SEED, &kind, owner.address.as_ref(), &[owner.key_bump]];
            let space = owner_key_fixed_len(owner.kind);
            anchor_lang::create_account_signed(payer, &account, space, &crate::ID, &seeds)?;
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
    anchor_lang::realloc_account(&mut account, grown_len, payer, true)?;

    let mut data = account.try_borrow_mut()?;
    let entry = data.get_mut(listed_len..).ok_or(BunkerError::WrongKeyAccount)?;
    entry.copy_from_slice(bunker.as_ref());

    Ok(())
}

/// The accounts of the registry's `label_bunker_vault` for vault 0 of a new bunker.
pub(crate) struct DefaultVaultLabel<'a> {
    pub(crate) payer: &'a AccountView,
    pub(crate) bunker: &'a AccountView,
    pub(crate) vault: &'a AccountView,
    pub(crate) book: &'a AccountView,
    pub(crate) system_program: &'a AccountView,
}

impl DefaultVaultLabel<'_> {
    /// The registry's `label_bunker_vault`, signed by the bunker. The registry derives every account
    /// from the create key and the vault's index, and accepts no other signer.
    pub(crate) fn invoke(&self, create_key: &Address, bunker_bump: u8) -> Result<()> {
        let metas = [
            InstructionAccount::new(self.payer.address(), true, true),
            InstructionAccount::new(self.bunker.address(), false, true),
            InstructionAccount::new(self.vault.address(), false, false),
            InstructionAccount::new(self.book.address(), true, false),
            InstructionAccount::new(self.system_program.address(), false, false),
        ];
        let data = [&LABEL_BUNKER_VAULT[..], create_key.as_ref(), &[DEFAULT_VAULT_INDEX]].concat();
        let instruction = InstructionView { program_id: &REGISTRY, accounts: &metas, data: &data };
        let accounts = [*self.payer, *self.bunker, *self.vault, *self.book, *self.system_program];

        let bump = [bunker_bump];
        let seeds = [Seed::from(BUNKER_SEED), Seed::from(create_key.as_ref()), Seed::from(&bump)];
        invoke_signed_with_slice(&instruction, &accounts, &[PdaSigner::from(&seeds)])
    }
}
