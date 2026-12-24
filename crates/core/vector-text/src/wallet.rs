//! The Vector account of a verifier: its identity, its addresses and its nonces.

use crate::identity::VectorIdentityTail;
use intents_engine::create_program_address;
use intents_spec::Address as SpecAddress;
use solana_address::Address;
use solana_program_error::ProgramError;

use crate::vector::{NonceAccount, StoredIdentity, VectorHeader, VECTOR_SEED};
use crate::Deployment;

/// The identity of a verifier: the owner's key without the scope tail, and what `Expand` added. The
/// registry finds the scope from the system wallet, so the verifier only checks that the tail parses.
#[derive(Clone, Copy)]
pub struct Identity<'a> {
    pub key: &'a [u8],
    pub added: &'a [u8],
}

impl<'a> Identity<'a> {
    pub fn read(data: &'a [u8], key_len: usize) -> Result<Self, ProgramError> {
        let stored = StoredIdentity::read(data).ok_or(ProgramError::InvalidAccountData)?;
        let (key, tail) = stored.key_and_tail.split_at_checked(key_len).ok_or(ProgramError::InvalidAccountData)?;
        VectorIdentityTail::parse(tail).map_err(|_| ProgramError::InvalidAccountData)?;

        Ok(Self { key, added: stored.added })
    }

    /// The identity of an account that names this verifier. The caller checks that Vector owns it.
    pub fn of_verifier(data: &'a [u8], deployment: &Deployment<'_>, key_len: usize) -> Result<Self, ProgramError> {
        require_verifier(data, deployment)?;

        Self::read(data, key_len)
    }
}

/// Refuses an account of another verifier.
pub fn require_verifier(data: &[u8], deployment: &Deployment<'_>) -> Result<(), ProgramError> {
    if &VectorHeader::read(data)?.verifier != deployment.verifier {
        return Err(ProgramError::IncorrectProgramId);
    }

    Ok(())
}

pub struct Wallet {
    address: Address,
    main_nonce: [u8; 32],
    system: Address,
}

impl Wallet {
    /// Reads the account at `address` that Vector owns, as the caller checked.
    pub fn read(
        address: &Address,
        data: &[u8],
        deployment: &Deployment<'_>,
        key_len: usize,
    ) -> Result<Self, ProgramError> {
        Identity::of_verifier(data, deployment, key_len)?;
        let header = VectorHeader::read_initialized(data)?;
        let vector = SpecAddress(deployment.vector.to_bytes());
        let main = create_program_address(&[VECTOR_SEED, &header.seed], header.bump, &vector);

        if main != Some(SpecAddress(address.to_bytes())) {
            return Err(ProgramError::InvalidSeeds);
        }

        let system = create_program_address(&[address.as_ref()], header.system_bump, &vector);
        let system = Address::new_from_array(system.ok_or(ProgramError::InvalidSeeds)?.0);

        Ok(Self { address: *address, main_nonce: header.nonce, system })
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn system(&self) -> &Address {
        &self.system
    }

    pub fn main_nonce(&self) -> [u8; 32] {
        self.main_nonce
    }

    /// The nonce that a text at the lane `address` signs. The caller checks that Vector owns the lane.
    pub fn lane_nonce(&self, address: &Address, data: &[u8]) -> Result<[u8; 32], ProgramError> {
        if address == self.address() {
            return Err(ProgramError::InvalidAccountOwner);
        }

        let lane = NonceAccount::read(data)?;
        if &lane.vector != self.address() {
            return Err(ProgramError::InvalidAccountData);
        }

        Ok(solana_sha256_hasher::hashv(&[&lane.nonce, &self.main_nonce]).to_bytes())
    }
}
