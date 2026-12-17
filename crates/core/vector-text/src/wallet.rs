//! The Vector account of a verifier: its identity, its addresses, its scope and its nonces.

use intents_engine::{create_program_address, find_program_address};
use intents_spec::registry::vector_identity::{VectorIdentityTail, VectorScope};
use intents_spec::{Address as SpecAddress, REGISTRY_PROGRAM};
use solana_address::Address;
use solana_program_error::ProgramError;

use crate::vector::{IdentityBytes, NonceAccount, VectorHeader, VECTOR_SEED};
use crate::Deployment;

/// The identity of a verifier: `key || scope || index`, then what `Expand` added.
pub struct Identity<'a> {
    pub key: &'a [u8],
    pub added: &'a [u8],
    pub scope: VectorScope,
}

impl<'a> Identity<'a> {
    pub fn read(data: &'a [u8], key_len: usize) -> Result<Self, ProgramError> {
        let identity = IdentityBytes::read(data).ok_or(ProgramError::InvalidAccountData)?;
        let (key, tail) = identity.key.split_at_checked(key_len).ok_or(ProgramError::InvalidAccountData)?;
        let tail = VectorIdentityTail::parse(tail).map_err(|_| ProgramError::InvalidAccountData)?;

        Ok(Self { key, added: identity.added, scope: tail.scope })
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
    scope: VectorScope,
}

impl Wallet {
    /// Reads the account at `address` that Vector owns, as the caller checked.
    pub fn read(
        address: &Address,
        data: &[u8],
        deployment: &Deployment<'_>,
        key_len: usize,
    ) -> Result<Self, ProgramError> {
        let scope = Identity::of_verifier(data, deployment, key_len)?.scope;
        let header = VectorHeader::read_initialized(data)?;
        let vector = SpecAddress(deployment.vector.to_bytes());
        let main = create_program_address(&[VECTOR_SEED, &header.seed], header.bump, &vector);

        if main != Some(SpecAddress(address.to_bytes())) {
            return Err(ProgramError::InvalidSeeds);
        }

        let system = create_program_address(&[address.as_ref()], header.system_bump, &vector);
        let system = Address::new_from_array(system.ok_or(ProgramError::InvalidSeeds)?.0);

        Ok(Self { address: *address, main_nonce: header.nonce, system, scope })
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn system(&self) -> &Address {
        &self.system
    }

    /// The registry account that governs the wallet. An own scope is the PDA of the system wallet, so the
    /// account must exist: the registry refuses a missing or foreign account.
    pub fn scope(&self) -> Result<Address, ProgramError> {
        let system = SpecAddress(self.system.to_bytes());
        let derive_own = |seeds: &[&[u8]]| find_program_address(seeds, &REGISTRY_PROGRAM);
        let scope = self.scope.address(&system, derive_own).map_err(|_| ProgramError::InvalidSeeds)?;

        Ok(Address::new_from_array(scope.0))
    }

    pub fn has_own_scope(&self) -> bool {
        matches!(self.scope, VectorScope::Own)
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
