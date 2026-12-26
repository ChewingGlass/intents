//! One step of a bundle, read through the positions in `StepCore::accounts`: its four documents, its
//! nested call, and its chain. `execute`, `check_render` and `check_direct` share it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::is_uninitialized;
use intents_engine::{Payers, PresentSigner, SignerKind};
use intents_spec::{Address as SpecAddress, Runs};

use crate::error::RegistryError;
use crate::instructions::StepCore;
use crate::state::index::ReleaseCutoff;
use crate::state::spec_address;
use crate::verify::chained::ChainedMask;
use crate::verify::nested::StepAccounts;
use crate::verify::registry::{ApprovedRecipe, StepVersions};
use crate::verify::{collect_sized, refused, PayerAddresses};

/// The accounts of an `execute` call: its three fixed accounts, then the remaining accounts, which a
/// step's positions index.
pub struct Lookup<'v> {
    pub fee_payer: AccountView,
    pub rent_payer: AccountView,
    pub system_program: AccountView,
    pub remaining: &'v [AccountView],
}

impl Lookup<'_> {
    pub fn payers(&self) -> PayerAddresses {
        PayerAddresses { fee: spec_address(self.fee_payer.address()), rent: spec_address(self.rent_payer.address()) }
    }

    pub fn view(&self, address: &SpecAddress) -> Option<AccountView> {
        let named = |view: &&AccountView| view.address().as_ref() == address.0;
        let fixed = [&self.fee_payer, &self.rent_payer, &self.system_program];

        fixed.into_iter().find(named).or_else(|| self.remaining.iter().find(named)).copied()
    }

    pub fn step_accounts(&self, positions: &[u8]) -> Result<Vec<AccountView>> {
        step_accounts(self.remaining, positions)
    }
}

/// The accounts of an instruction of the registry, by address.
pub trait InstructionAccounts {
    fn find(&self, address: &SpecAddress) -> Option<AccountView>;
}

impl InstructionAccounts for Lookup<'_> {
    fn find(&self, address: &SpecAddress) -> Option<AccountView> {
        self.view(address)
    }
}

impl InstructionAccounts for &[AccountView] {
    fn find(&self, address: &SpecAddress) -> Option<AccountView> {
        self.iter().find(|view| view.address().as_ref() == address.0).copied()
    }
}

/// The account at each of `positions` in `accounts`.
pub fn step_accounts(accounts: &[AccountView], positions: &[u8]) -> Result<Vec<AccountView>> {
    let view = |position: &u8| accounts.get(usize::from(*position)).copied();

    collect_sized(positions.iter().map(|position| view(position).ok_or(RegistryError::WrongStepAccounts.into())))
}

/// A step's documents and accounts, borrowed in place.
pub struct LoadedStep<'a> {
    pub versions: StepVersions<'a>,
    pub accounts: StepAccounts<'a>,
    /// The implementation's table and a builder's last round.
    pub chain: &'a [AccountView],
}

impl<'a> LoadedStep<'a> {
    /// `passed` holds the step's accounts in the order of its positions.
    pub fn load(passed: &'a [AccountView], step: &StepCore<'a>) -> Result<Self> {
        let (fixed, rest) = passed.split_first_chunk::<4>().ok_or(RegistryError::WrongStepAccounts)?;
        let accounts = StepAccounts::split(rest, step)?;
        let chain = step.chain_len.first(accounts.own).ok_or(RegistryError::WrongRecipeAccount)?;

        Ok(Self { versions: StepVersions::load(fixed.each_ref())?, accounts, chain })
    }

    /// The step's approved recipe under `cutoff`. A read fails, and so does an implementation that
    /// does not run as `runs` says.
    pub fn recipe<'d>(
        &'d self,
        step: &'d StepCore<'d>,
        payers: Payers<'d>,
        runs: Runs,
        unmeasured: ChainedMask,
        cutoff: &ReleaseCutoff,
    ) -> Result<ApprovedRecipe<'d>> {
        let approved = self.versions.recipe(step.intent, payers, step.builder_stated, unmeasured, cutoff)?;
        let recipe = approved.recipe();

        match (runs, recipe.implementation().runs().map_err(refused)?) {
            (Runs::Execute, Runs::Execute) | (Runs::Direct, Runs::Direct) => Ok(()),
            (Runs::Execute, Runs::Direct) => Err(RegistryError::RunsDirect),
            (Runs::Direct, Runs::Execute) => Err(RegistryError::NotDirect),
        }?;

        require!(!recipe.interface().is_read(), RegistryError::WrongRecipeKind);

        Ok(approved)
    }
}

/// Each signer input is one of `wallets` or a new account. The verifier calls a check with every
/// account unsigned, so `execute` checks the signer flags when the call runs.
pub fn check_signer_inputs(
    signers: &[PresentSigner],
    wallets: &[SpecAddress],
    find: impl Fn(&SpecAddress) -> Option<AccountView>,
) -> Result<()> {
    let mut authorities = signers.iter().filter(|signer| signer.kind == SignerKind::Authority);
    require!(authorities.all(|signer| wallets.contains(&signer.address)), RegistryError::UnexpectedSigner);

    check_new_accounts(signers, wallets, find)
}

/// Each input that the interface declares a new account is a System account with no data, and is
/// neither one of `wallets` nor another signer input. A wallet can hold nothing too, so its content
/// proves nothing. Anyone can send lamports to an address that a proposal publishes, so a new
/// account may hold lamports, and each create of one accepts them.
pub fn check_new_accounts(
    signers: &[PresentSigner],
    wallets: &[SpecAddress],
    find: impl Fn(&SpecAddress) -> Option<AccountView>,
) -> Result<()> {
    let named_once = |address| signers.iter().filter(|signer| signer.address == address).count() == 1;
    let mut created = signers.iter().filter(|signer| signer.kind == SignerKind::NewAccount).map(|new| new.address);
    let valid = |new: SpecAddress| {
        find(&new).is_some_and(|view| is_uninitialized(&view)) && named_once(new) && !wallets.contains(&new)
    };
    require!(created.all(valid), RegistryError::NotNewAccount);

    Ok(())
}
