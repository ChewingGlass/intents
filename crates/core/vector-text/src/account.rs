use intents_inner_intent::{GuardCheck, ScopedCheck, REGISTRY};
use intents_spec::scope::Scope;
use intents_spec::vector_identity::{VectorIdentityTail, VectorScope};
use intents_spec::Address as SpecAddress;
use pinocchio::{account::Ref, error::ProgramError, AccountView, Address};
use vector_signer::{NonceAccount, VectorAccount};

use crate::Deployment;

pub struct Wallet<'a> {
    view: &'a AccountView,
    main_nonce: [u8; 32],
    system: Address,
    scope: VectorScope,
    program: &'a Address,
}

impl<'a> Wallet<'a> {
    pub fn read(view: &'a AccountView, deployment: &Deployment<'a>, key_len: usize) -> Result<Self, ProgramError> {
        let data = verifier_account(view, deployment)?;

        Self::parse(view, &data, deployment, key_len)
    }

    /// Reads the wallet from `data`, which [`verifier_account`] returned for `view`.
    pub fn parse(
        view: &'a AccountView,
        data: &[u8],
        deployment: &Deployment<'a>,
        key_len: usize,
    ) -> Result<Self, ProgramError> {
        let scope = Identity::read(data, key_len)?.scope;
        let header = VectorAccount::load(data)?;
        let seeds: &[&[u8]] = &[vector_signer::VECTOR_SEED, &header.seed, &[header.bump]];

        if Address::create_program_address(seeds, deployment.vector)? != *view.address() {
            return Err(ProgramError::InvalidSeeds);
        }

        let system =
            Address::create_program_address(&[view.address().as_ref(), &[header.system_bump]], deployment.vector)?;

        Ok(Self { view, main_nonce: header.nonce, system, scope, program: deployment.vector })
    }

    pub fn address(&self) -> &Address {
        self.view.address()
    }

    pub fn system(&self) -> &Address {
        &self.system
    }

    /// The registry account that governs the wallet. An own scope is the PDA of the system wallet, so the
    /// account must exist: the registry refuses a missing or foreign account.
    pub fn scope(&self) -> Result<Address, ProgramError> {
        let system = SpecAddress(self.system.to_bytes());
        let derive_own =
            |seeds: &[&[u8]]| Some(SpecAddress(Address::find_program_address(seeds, &REGISTRY).0.to_bytes()));
        let scope = self.scope.address(&system, derive_own).map_err(|_| ProgramError::InvalidSeeds)?;

        Ok(Address::new_from_array(scope.0))
    }

    pub fn has_own_scope(&self) -> bool {
        matches!(self.scope, VectorScope::Own)
    }

    pub fn effective_nonce(&self, lane: Option<&AccountView>) -> Result<[u8; 32], ProgramError> {
        let main = self.main_nonce;
        let Some(lane) = lane else { return Ok(main) };

        if !lane.owned_by(self.program) || lane.address() == self.address() {
            return Err(ProgramError::InvalidAccountOwner);
        }

        let data = lane.try_borrow()?;
        let nonce = NonceAccount::load_unchecked(&data)?;

        if &nonce.vector != self.address() {
            return Err(ProgramError::InvalidAccountData);
        }

        Ok(solana_sha256_hasher::hashv(&[&nonce.nonce, &main]).to_bytes())
    }
}

pub fn verifier_account<'a>(view: &'a AccountView, deployment: &Deployment<'_>) -> Result<Ref<'a, [u8]>, ProgramError> {
    if !view.owned_by(deployment.vector) {
        return Err(ProgramError::InvalidAccountOwner);
    }

    let data = view.try_borrow()?;

    if &VectorAccount::load_unchecked(&data)?.verifier != deployment.verifier {
        return Err(ProgramError::IncorrectProgramId);
    }

    Ok(data)
}

pub struct Identity<'a> {
    pub key: &'a [u8],
    pub added: &'a [u8],
    pub scope: VectorScope,
}

impl<'a> Identity<'a> {
    pub fn read(data: &'a [u8], key_len: usize) -> Result<Self, ProgramError> {
        let (key, added) = vector_interface::key_and_added(data).ok_or(ProgramError::InvalidAccountData)?;
        let (key, tail) = key.split_at_checked(key_len).ok_or(ProgramError::InvalidAccountData)?;

        let tail = VectorIdentityTail::parse(tail).map_err(|_| ProgramError::InvalidAccountData)?;

        Ok(Self { key, added, scope: tail.scope })
    }
}

pub fn scope_account<'a>(address: &Address, accounts: &'a [AccountView]) -> Result<ScopeAccount<'a>, ProgramError> {
    let (view, remaining) = accounts.split_first().ok_or(ProgramError::NotEnoughAccountKeys)?;
    if view.address() != address || !view.owned_by(&REGISTRY) {
        return Err(ProgramError::InvalidAccountData);
    }

    let data = view.try_borrow()?;
    let scope = Scope::parse(&data).map_err(|_| ProgramError::InvalidAccountData)?;
    let guard = scope.header.guard().map_err(|_| ProgramError::InvalidAccountData)?;
    let Some(guard) = guard else { return Ok(ScopeAccount { scope: Some(view), guard: None, remaining }) };
    let (accounts, remaining) = remaining.split_first_chunk().ok_or(ProgramError::NotEnoughAccountKeys)?;
    let [program, config, counter, _wallet] = accounts;
    if program.address().as_ref() != guard.program.0
        || !program.executable()
        || config.address().as_ref() != guard.config.0
        || !config.owned_by(program.address())
        || !counter.owned_by(program.address())
        || !counter.is_writable()
    {
        return Err(ProgramError::InvalidAccountData);
    }

    Ok(ScopeAccount { scope: Some(view), guard: Some(accounts), remaining })
}

#[derive(Clone, Copy)]
pub struct ScopeAccount<'a> {
    pub scope: Option<&'a AccountView>,
    pub guard: Option<&'a [AccountView; 4]>,
    pub remaining: &'a [AccountView],
}

impl<'a> ScopeAccount<'a> {
    pub fn check(&self, vector: &'a AccountView, sysvar: &'a AccountView) -> Option<ScopedCheck<'a>> {
        self.scope.map(|scope| {
            let guard = self.guard.map(|accounts| GuardCheck { accounts, vector, sysvar });

            ScopedCheck { scope, guard }
        })
    }

    pub fn roles(&self) -> impl Iterator<Item = &'a AccountView> + Clone {
        self.scope.into_iter().chain(self.guard.into_iter().flatten())
    }
}
