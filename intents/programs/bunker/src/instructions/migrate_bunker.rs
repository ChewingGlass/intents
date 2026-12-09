//! The move of a `BunkerV2` account to `BunkerV1`, and of the message age from the vault's wallet
//! lookup to the bunker. Only this module reads the old layouts. It goes away once devnet holds no
//! `BunkerV2` account.

use anchor_lang::bytemuck::{self, Pod, Zeroable};
use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{MessageAge, BUNKER_HEADER_LEN, BUNKER_RESERVED_LEN, WALLET_LOOKUP_LEN};

use crate::state::{BunkerV1, WalletLookupV1, BUNKER_SEED, BUNKER_VERSION, VAULT_SEED, WALLET_LOOKUP_SEED};
use crate::BunkerError;

/// Anyone can send it, because it writes the bunker's own owner, nonces, scope and message age in
/// the new layout and takes only the rent of the added bytes from the payer. A bunker that is
/// already a `BunkerV1` is left as it is.
///
/// The wallet lookup is a required account, so that a sender cannot leave out a lookup that holds
/// the owner's age. A vault with no lookup passes the empty account at its address.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_owner: Address)]
pub struct MigrateBunker {
    #[account(mut)]
    pub payer: Signer,
    // allow-unsigned-write: the migration writes only the bunker's own values in the new layout.
    #[account(mut, seeds = [BUNKER_SEED, _owner.as_ref()], bump, owner = crate::ID @ BunkerError::WrongAccount)]
    pub bunker: UncheckedAccount,
    #[account(seeds = [VAULT_SEED, _owner.as_ref()], bump)]
    pub vault: UncheckedAccount,
    // allow-unsigned-write: the migration zeroes only the age that the bunker then holds.
    #[account(mut, seeds = [WALLET_LOOKUP_SEED, vault.address().as_ref()], bump)]
    pub wallet_lookup: UncheckedAccount,
    pub system_program: Program<System>,
}

/// The header of a bunker before `BunkerV1`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BunkerV2 {
    owner: [u8; 32],
    version: u8,
    owner_kind: u8,
    epoch: [u8; 32],
    lanes: [[u8; 32]; 8],
    bump: u8,
    vault_bump: u8,
    scope_mode: u8,
    reserved: [u8; 3],
}

/// The first 8 bytes of the SHA-256 of `account:BunkerV2`.
const BUNKER_V2_DISCRIMINATOR: [u8; 8] = [197, 31, 66, 241, 185, 128, 178, 110];
const BUNKER_V2_VERSION: u8 = 2;
const BUNKER_V2_LEN: usize = 328;
/// The bytes that the header gains. The scope's count and entries move by this much.
const HEADER_GROWTH: usize = BUNKER_HEADER_LEN - BUNKER_V2_LEN;

/// The wallet lookup before its age moved to the bunker.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WalletLookupWithAge {
    version: u8,
    owner: [u8; 32],
    bump: u8,
    max_message_age_seconds: [u8; 4],
    reserved: [u8; 2],
}

const _: () = {
    assert!(core::mem::size_of::<BunkerV2>() == BUNKER_V2_LEN);
    assert!(core::mem::align_of::<BunkerV2>() == 1);
    assert!(core::mem::offset_of!(BunkerV2, version) == 32);
    assert!(core::mem::offset_of!(BunkerV2, owner_kind) == 33);
    assert!(core::mem::offset_of!(BunkerV2, epoch) == 34);
    assert!(core::mem::offset_of!(BunkerV2, lanes) == 66);
    assert!(core::mem::offset_of!(BunkerV2, bump) == 322);
    assert!(core::mem::offset_of!(BunkerV2, vault_bump) == 323);
    assert!(core::mem::offset_of!(BunkerV2, scope_mode) == 324);
    assert!(core::mem::offset_of!(BunkerV2, reserved) == 325);
    assert!(BUNKER_HEADER_LEN > BUNKER_V2_LEN);
    assert!(core::mem::size_of::<WalletLookupWithAge>() == WALLET_LOOKUP_LEN - 8);
    assert!(core::mem::size_of::<WalletLookupWithAge>() == core::mem::size_of::<WalletLookupV1>());
    assert!(core::mem::align_of::<WalletLookupWithAge>() == 1);
    assert!(core::mem::offset_of!(WalletLookupWithAge, max_message_age_seconds) == 34);
    assert!(core::mem::offset_of!(WalletLookupWithAge, reserved) == 38);
};

/// The layout that a bunker's account holds.
#[allow(clippy::large_enum_variant, reason = "the handler holds one value on its stack and moves it once")]
enum Layout {
    Current,
    V2(BunkerV2),
}

impl Layout {
    /// A `BunkerV2` must hold the owner of its seeds, values that version 2 defines, and a length
    /// that holds exactly its scope's entries.
    fn read(data: &[u8], owner: &Address) -> Result<Self> {
        let (discriminator, rest) = data.split_first_chunk::<8>().ok_or(BunkerError::WrongVersion)?;
        if discriminator.as_slice() == BunkerV1::DISCRIMINATOR {
            return Ok(Self::Current);
        }

        require!(*discriminator == BUNKER_V2_DISCRIMINATOR, BunkerError::WrongVersion);
        let (header, tail) = rest.split_first_chunk::<BUNKER_V2_LEN>().ok_or(BunkerError::WrongVersion)?;
        let header: BunkerV2 = bytemuck::pod_read_unaligned(header);
        let (count, entries) = tail.split_first_chunk::<4>().ok_or(BunkerError::WrongVersion)?;
        let entries_len = usize::try_from(u32::from_le_bytes(*count))
            .ok()
            .and_then(|count| count.checked_mul(sdp_intents_bunker_text::SCOPE_ENTRY_LEN));
        let known = header.version == BUNKER_V2_VERSION
            && sdp_intents_owner_schemes::OwnerKind::try_from(header.owner_kind).is_ok()
            && sdp_intents_bunker_text::ScopeMode::try_from(header.scope_mode).is_ok()
            && header.reserved == [0; 3]
            && entries_len == Some(entries.len());
        require!(known, BunkerError::WrongVersion);
        require!(header.owner == owner.to_bytes(), BunkerError::WrongAccount);

        Ok(Self::V2(header))
    }
}

impl MigrateBunker {
    pub fn handler(ctx: &mut Context<Self>, owner: &Address) -> Result<()> {
        let accounts = &ctx.accounts;
        let layout = Layout::read(&accounts.bunker.account().try_borrow()?, owner)?;
        let old = match layout {
            Layout::Current => return Ok(()),
            Layout::V2(old) => old,
        };

        let maximum = accounts.take_lookup_age(owner)?;

        accounts.rewrite(&old, maximum)
    }

    /// The age that the vault's lookup holds, or the default for a vault without a lookup or with a
    /// zero age. The lookup's age bytes are then zero, as `WalletLookupV1.reserved` requires.
    fn take_lookup_age(&self, owner: &Address) -> Result<MessageAge> {
        let mut lookup = *self.wallet_lookup.account();
        if lookup.owned_by(&anchor_lang::system_program::ID) && lookup.data_len() == 0 {
            return Ok(MessageAge::DEFAULT);
        }

        require!(lookup.owned_by(&crate::ID), BunkerError::WrongAccount);
        let mut data = lookup.try_borrow_mut()?;
        require!(data.len() == WALLET_LOOKUP_LEN, BunkerError::BadData);
        let (discriminator, rest) = data.split_first_chunk_mut::<8>().ok_or(BunkerError::BadData)?;
        require!(discriminator.as_slice() == WalletLookupV1::DISCRIMINATOR, BunkerError::BadData);
        let stored: &mut WalletLookupWithAge = bytemuck::try_from_bytes_mut(rest).map_err(|_| BunkerError::BadData)?;
        require!(stored.version == 1 && stored.reserved == [0; 2], BunkerError::BadData);
        require!(stored.owner == owner.to_bytes(), BunkerError::WrongAccount);

        let seconds = u32::from_le_bytes(stored.max_message_age_seconds);
        let maximum = match seconds {
            0 => MessageAge::DEFAULT,
            seconds => MessageAge::try_from(seconds).map_err(|_| BunkerError::BadData)?,
        };
        stored.max_message_age_seconds = [0; 4];

        Ok(maximum)
    }

    /// Grows the account, moves the scope's count and entries past the new header, and writes the
    /// `BunkerV1` discriminator and header. `copy_within` copies overlapping ranges as a move.
    fn rewrite(&self, old: &BunkerV2, maximum: MessageAge) -> Result<()> {
        let mut account = *self.bunker.account();
        let old_len = account.data_len();
        let new_len = old_len.checked_add(HEADER_GROWTH).ok_or(BunkerError::BadData)?;
        anchor_lang::realloc_account(&mut account, new_len, self.payer.account(), true)?;

        let mut data = account.try_borrow_mut()?;
        let tail = 8 + BUNKER_V2_LEN..old_len;
        require!(data.len() == new_len && data.get(tail.clone()).is_some(), BunkerError::BadData);
        data.copy_within(tail, 8 + BUNKER_HEADER_LEN);

        let (discriminator, rest) = data.split_first_chunk_mut::<8>().ok_or(BunkerError::BadData)?;
        *discriminator = <[u8; 8]>::try_from(BunkerV1::DISCRIMINATOR).map_err(|_| BunkerError::BadData)?;
        let header = rest.get_mut(..BUNKER_HEADER_LEN).ok_or(BunkerError::BadData)?;
        let header: &mut BunkerV1 = bytemuck::try_from_bytes_mut(header).map_err(|_| BunkerError::BadData)?;
        *header = BunkerV1 {
            owner: Address::new_from_array(old.owner),
            version: BUNKER_VERSION,
            owner_kind: old.owner_kind,
            epoch: old.epoch,
            lanes: old.lanes,
            bump: old.bump,
            vault_bump: old.vault_bump,
            scope_mode: old.scope_mode,
            max_message_age: maximum.into(),
            reserved: [0; BUNKER_RESERVED_LEN],
        };

        Ok(())
    }
}
