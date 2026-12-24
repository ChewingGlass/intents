//! The parts of Blueshift's Vector program that a text verifier reads: the instruction tags, the
//! account layouts and the seed. `vector-signer` defines them for a client. This crate repeats them,
//! because that crate depends on pinocchio. The tests of `text-ed25519` compare both.

use bytemuck::{Pod, Zeroable};
use solana_address::Address;
use solana_program_error::ProgramError;

pub const ADVANCE: u8 = 0;
pub const PASSTHROUGH: u8 = 1;
pub const WITHDRAW: u8 = 3;
pub const CLOSE: u8 = 4;
pub const CLOSE_NONCE: u8 = 6;
pub const MIGRATE: u8 = 7;

pub const VECTOR_SEED: &[u8] = b"vector";

pub const IDENTITY_OFFSET: usize = 112;
/// The key length is a little-endian `u16`.
pub const KEY_LEN_OFFSET: usize = 106;

/// The header of a Vector account. A zero nonce marks an account that `Initialize` did not complete.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct VectorHeader {
    pub nonce: [u8; 32],
    pub seed: [u8; 32],
    pub verifier: Address,
    pub created: [u8; 8],
    pub bump: u8,
    pub system_bump: u8,
    pub key_len: [u8; 2],
    pub padding: [u8; 4],
}

const _: () = assert!(core::mem::size_of::<VectorHeader>() == IDENTITY_OFFSET);
const _: () = assert!(core::mem::align_of::<VectorHeader>() == 1);
const _: () = assert!(core::mem::offset_of!(VectorHeader, seed) == 32);
const _: () = assert!(core::mem::offset_of!(VectorHeader, verifier) == 64);
const _: () = assert!(core::mem::offset_of!(VectorHeader, created) == 96);
const _: () = assert!(core::mem::offset_of!(VectorHeader, bump) == 104);
const _: () = assert!(core::mem::offset_of!(VectorHeader, system_bump) == 105);
const _: () = assert!(core::mem::offset_of!(VectorHeader, key_len) == KEY_LEN_OFFSET);

impl VectorHeader {
    /// The header of any Vector account, complete or not.
    pub fn read(data: &[u8]) -> Result<&Self, ProgramError> {
        let header = data.get(..IDENTITY_OFFSET).ok_or(ProgramError::InvalidAccountData)?;

        bytemuck::try_from_bytes(header).map_err(|_| ProgramError::InvalidAccountData)
    }

    /// Whether `Migrate` moved the account to another key or verifier. Its address commits to the first
    /// key, so anyone who holds that key can create the address again after a `Close`.
    pub fn is_migrated(data: &[u8]) -> Result<bool, ProgramError> {
        let header = Self::read(data)?;
        let identity = StoredIdentity::read(data).ok_or(ProgramError::InvalidAccountData)?;

        Ok(solana_sha256_hasher::hashv(&[header.verifier.as_ref(), identity.key_and_tail]).to_bytes() != header.seed)
    }

    /// The header of an account that `Initialize` completed.
    pub fn read_initialized(data: &[u8]) -> Result<&Self, ProgramError> {
        let header = Self::read(data)?;
        if header.nonce == [0; 32] {
            return Err(ProgramError::InvalidAccountData);
        }

        Ok(header)
    }
}

/// The identity of a Vector account: the bytes that `Initialize` stored, which are the owner's key and
/// the scope tail, and what the verifier's `Expand` added after them.
pub struct StoredIdentity<'a> {
    pub key_and_tail: &'a [u8],
    pub added: &'a [u8],
}

impl<'a> StoredIdentity<'a> {
    pub fn read(data: &'a [u8]) -> Option<Self> {
        let stored_len = u16::from_le_bytes(*data.get(KEY_LEN_OFFSET..)?.first_chunk()?);
        let (key_and_tail, added) = data.get(IDENTITY_OFFSET..)?.split_at_checked(usize::from(stored_len))?;

        Some(Self { key_and_tail, added })
    }
}

/// A Vector nonce account, which is a lane of one Vector account.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct NonceAccount {
    pub nonce: [u8; 32],
    pub vector: Address,
    pub created: [u8; 8],
}

const _: () = assert!(core::mem::size_of::<NonceAccount>() == 72);
const _: () = assert!(core::mem::offset_of!(NonceAccount, vector) == 32);

impl NonceAccount {
    pub fn read(data: &[u8]) -> Result<&Self, ProgramError> {
        bytemuck::try_from_bytes(data).map_err(|_| ProgramError::InvalidAccountData)
    }
}

/// Whether `data` is Vector's `Close` of the signing account.
pub fn is_close(data: &[u8]) -> bool {
    data == [CLOSE]
}

/// Whether `data` starts an instruction that a direct op may sign as the Vector address.
pub fn is_wallet_instruction(data: &[u8]) -> bool {
    data.first().is_some_and(|tag| [MIGRATE, WITHDRAW, CLOSE, CLOSE_NONCE].contains(tag))
}
