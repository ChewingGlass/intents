use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::system_program::{self, Transfer};
use sdp_intents_bunker_text::offchain::SignedForm;
use sdp_intents_bunker_text::{
    bunker_scope_text, organization_name_hash, ScopeEdit, ScopeEffect, ScopeEntry, ScopeError, ScopeMode, ScopeRent,
    ScopeRule,
};
use sdp_intents_inner_intent::REGISTRY;
use sdp_intents_spec::registry::ORGANIZATION_SEED;

use crate::owner_signature::{self, OwnerSignatureArgs};
use crate::scope_check::position;
use crate::state::{Bunker, VaultSigner, BUNKER_SEED, OWNER_KEY_SEED, VAULT_SEED};
use crate::{policy, BunkerError, CLUSTER};

/// The owner's signed change of the vault's scope. The vault pays the rent of the entries that the
/// text adds, and gets back the rent of the entries that it removes.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_vault_index: u8)]
pub struct Scope {
    // allow-unsigned-write: the owner signs the scope text and the epoch's nonce.
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    // allow-unsigned-write: the vault pays or gets back only the rent that the owner's text names.
    #[account(mut, seeds = [VAULT_SEED, bunker.address().as_ref(), core::slice::from_ref(&_vault_index)], bump)]
    pub vault: UncheckedAccount,
    pub system_program: Program<System>,
    /// The owner's key account, for a kind that stores its key. An Ed25519 owner passes the bunker
    /// program in its place.
    #[account(seeds = [OWNER_KEY_SEED, core::slice::from_ref(&bunker.owner_kind), bunker.owner.as_ref()], bump,
        owner = crate::ID @ BunkerError::WrongKeyAccount)]
    pub owner_key: Option<UncheckedAccount>,
}

/// Each name is a rule in its canonical form, such as `interface:chewing.glass/token.transfer@^1`.
/// `mode` is a `ScopeMode` byte.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeArgs<'a> {
    /// The vault that the scope text names, and that pays or gets back the rent.
    pub vault_index: u8,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub mode: u8,
    pub issued_at: u64,
    pub expires_at: u64,
    /// The off-chain message header around the text, or empty for the raw text.
    pub envelope: Vec<u8>,
    pub signature: OwnerSignatureArgs<'a>,
}

/// The rules of a text, each with the entry that the bunker stores for it.
struct NamedEntries<'a> {
    rules: Vec<ScopeRule<'a>>,
    entries: Vec<ScopeEntry>,
}

impl Scope {
    pub fn handler(ctx: &mut Context<Self>, args: &ScopeArgs<'_>) -> Result<()> {
        let accounts = &mut ctx.accounts;
        let form = owner_signature::signed_form(&args.envelope)?;
        let mode = ScopeMode::try_from(args.mode).map_err(|_| BunkerError::BadData)?;
        let current = accounts.bunker.scope_mode()?;
        let allowed = current.may_become(mode)
            && (args.add.is_empty() || current.may_add())
            && (args.remove.is_empty() || current.may_remove());
        require!(allowed, BunkerError::ScopeLocked);
        require!(!args.add.is_empty() || !args.remove.is_empty() || mode != current, BunkerError::NoScopeChange);

        let mut publishers = Vec::new();
        let add = named(&args.add, &mut publishers)?;
        let remove = named(&args.remove, &mut publishers)?;
        let edit = ScopeEdit { add: &add.rules, remove: &remove.rules, mode };
        accounts.authorize(args, &form, &edit)?;

        accounts.remove(&remove.entries)?;
        let vault = VaultSigner::new(accounts.bunker.address(), args.vault_index, ctx.bumps.vault);
        accounts.settle_rent(&add.entries, &vault)?;
        accounts.insert(&add.entries)?;
        accounts.bunker.scope_mode = mode.get();

        Ok(())
    }

    /// Verifies the owner's signature of the text, and moves the epoch so that it cannot replay.
    fn authorize(&mut self, args: &ScopeArgs<'_>, form: &SignedForm<'_>, edit: &ScopeEdit<'_>) -> Result<()> {
        let before = self.bunker.len();
        let after = before
            .checked_sub(edit.remove.len())
            .and_then(|kept| kept.checked_add(edit.add.len()))
            .ok_or(BunkerError::ScopeEntryConflict)?;
        let rent = ScopeRent::between(rent_for(before)?, rent_for(after)?);
        let maximum = self.bunker.max_message_age.get()?;
        let window = policy::window(args.issued_at, args.expires_at, maximum)?;
        let nonce = self.bunker.nonces().epoch_nonce();
        let vault = sdp_intents_spec::Address(self.vault.address().to_bytes());
        let effect = ScopeEffect { entries_after: after, rent };
        let text = bunker_scope_text(CLUSTER, &vault, edit, effect, &nonce, window);
        owner_signature::verify(&self.bunker, self.owner_key.as_ref(), form, &args.signature, &[text.as_bytes()])?;
        self.bunker.epoch = nonce.next(&args.signature.hash());

        Ok(())
    }

    /// Removes each entry, and keeps the rest in order.
    fn remove(&mut self, removed: &[ScopeEntry]) -> Result<()> {
        removed.iter().try_for_each(|entry| {
            let at = position(self.bunker.as_slice(), &entry.key).map_err(|_| BunkerError::ScopeEntryConflict)?;
            let tail = self.bunker.as_mut_slice().get_mut(at..).ok_or(BunkerError::ScopeEntryConflict)?;
            tail.rotate_left(1);
            self.bunker.pop().ok_or(BunkerError::ScopeEntryConflict)?;

            Ok(())
        })
    }

    /// Sizes the account for `added` more entries. The vault pays a shortfall of rent, and gets
    /// back a surplus.
    fn settle_rent(&mut self, added: &[ScopeEntry], signer: &VaultSigner) -> Result<()> {
        let capacity = self.bunker.len().checked_add(added.len()).ok_or(BunkerError::ScopeEntryConflict)?;
        self.bunker.resize_to_capacity(u32::try_from(capacity).map_err(|_| BunkerError::ScopeEntryConflict)?)?;
        let required = self.bunker.min_lamports()?;
        let held = self.bunker.account().lamports();
        let mut vault = *self.vault.account();

        match held.checked_sub(required) {
            Some(_) => self.bunker.refund(&mut vault)?,
            None => self.pay_rent(required.abs_diff(held), signer)?,
        }

        Ok(())
    }

    fn pay_rent(&mut self, lamports: u64, signer: &VaultSigner) -> Result<()> {
        let seeds = signer.seeds();
        let signer = [seeds.as_slice()];
        let transfer = Transfer { from: self.vault.try_cpi_handle_mut()?, to: self.bunker.try_cpi_handle_mut()? };

        system_program::transfer(CpiContext::new_with_signer(&system_program::ID, transfer, &signer), lamports)
    }

    /// Inserts each entry at its place by key. The account holds room for every one.
    fn insert(&mut self, added: &[ScopeEntry]) -> Result<()> {
        added.iter().try_for_each(|entry| {
            let at = match position(self.bunker.as_slice(), &entry.key) {
                Ok(_) => return Err(BunkerError::ScopeEntryConflict.into()),
                Err(at) => at,
            };
            self.bunker.try_push(*entry)?;
            let tail = self.bunker.as_mut_slice().get_mut(at..).ok_or(BunkerError::ScopeEntryConflict)?;
            tail.rotate_right(1);

            Ok(())
        })
    }
}

/// The rent-exempt balance of a bunker with `entries` entries.
fn rent_for(entries: usize) -> Result<u64> {
    let entries = u32::try_from(entries).map_err(|_| BunkerError::ScopeEntryConflict)?;

    anchor_lang::cpi::rent_exempt_lamports(Bunker::try_space_for(entries)?)
}

/// Parses each name, and builds its entry from the organization's registry account. `publishers`
/// keeps each organization's account, so that a text derives it once.
fn named<'a>(names: &'a [String], publishers: &mut Vec<(&'a str, Address)>) -> Result<NamedEntries<'a>> {
    let rules = names
        .iter()
        .map(|name| ScopeRule::parse(name).map_err(|_| BunkerError::BadScopeName.into()))
        .collect::<Result<Vec<_>>>()?;
    let entries = rules
        .iter()
        .map(|rule| {
            let publisher = publisher(rule.organization(), publishers);
            ScopeEntry::new(rule, &sdp_intents_spec::Address(publisher.to_bytes())).map_err(|error| match error {
                ScopeError::NameTooLong => BunkerError::ScopeNameTooLong.into(),
                ScopeError::BadName | ScopeError::NotCanonical | ScopeError::BadMode => {
                    BunkerError::BadScopeName.into()
                }
            })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(NamedEntries { rules, entries })
}

/// The registry account of `organization`, at `["org", SHA-256 of the organization]`.
fn publisher<'a>(organization: &'a str, publishers: &mut Vec<(&'a str, Address)>) -> Address {
    if let Some((_, known)) = publishers.iter().find(|(name, _)| *name == organization) {
        return *known;
    }

    let (address, _) =
        anchor_lang::find_program_address(&[ORGANIZATION_SEED, &organization_name_hash(organization)], &REGISTRY);
    publishers.push((organization, address));

    address
}
