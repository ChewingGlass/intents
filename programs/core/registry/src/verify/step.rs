//! One step of a bundle, read through the positions in `StepArgs::accounts`: its four documents, its
//! nested intents, and its chain. `execute`, `check_render` and `check_direct` share it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::Payers;
use intents_spec::registry::scope::Scope;
use intents_spec::{Address as SpecAddress, Runs};

use crate::error::RegistryError;
use crate::instructions::StepArgs;
use crate::state::fresh::FreshAccount;
use crate::verify::nested::NestedIntentAccounts;
use crate::verify::registry::{ApprovedRecipe, ApprovedVersions, StatedBumps};

/// The accounts of an `execute` call: the fee payer, the rent payer and the System program, then
/// the remaining accounts, which a step's positions index.
pub struct Lookup<'v> {
    pub fixed: [AccountView; 3],
    pub remaining: &'v [AccountView],
}

impl Lookup<'_> {
    pub fn fee_payer(&self) -> &AccountView {
        let [fee_payer, ..] = &self.fixed;

        fee_payer
    }

    pub fn rent_payer(&self) -> &AccountView {
        let [_, rent_payer, _] = &self.fixed;

        rent_payer
    }

    pub fn view(&self, address: &SpecAddress) -> Option<AccountView> {
        self.fixed.iter().chain(self.remaining).find(|view| view.address().as_ref() == address.0).copied()
    }

    pub fn step_accounts(&self, positions: &[u8]) -> Result<Vec<AccountView>> {
        step_accounts(self.remaining, positions)
    }
}

/// The account at each of `positions` in `accounts`.
pub fn step_accounts(accounts: &[AccountView], positions: &[u8]) -> Result<Vec<AccountView>> {
    let view = |position: &u8| accounts.get(usize::from(*position)).copied();

    positions.iter().map(|position| view(position).ok_or(RegistryError::WrongStepAccounts.into())).collect()
}

/// A step's documents and accounts, borrowed in place.
pub struct LoadedStep<'a> {
    pub versions: ApprovedVersions<'a>,
    pub nested: NestedIntentAccounts<'a>,
    /// The implementation's table and a builder's last round.
    pub chain: &'a [AccountView],
}

impl<'a> LoadedStep<'a> {
    /// `passed` holds the step's accounts in the order of its positions. `scope` checks the nested
    /// intents.
    pub fn load(passed: &'a [AccountView], step: &StepArgs<'a>, scope: Option<&'a Scope<'a>>) -> Result<Self> {
        let (fixed, rest) = passed.split_first_chunk::<4>().ok_or(RegistryError::WrongStepAccounts)?;
        let nested = NestedIntentAccounts::split(rest, step.nested, step.builder_program_data, scope)?;
        let chain = step.chain_len.first(nested.own).ok_or(RegistryError::WrongRecipeAccount)?;
        let [interface_index, implementation_index, interface, implementation] = fixed;
        let versions = ApprovedVersions::load([interface_index, implementation_index, interface, implementation])?;

        Ok(Self { versions, nested, chain })
    }

    /// The step's approved recipe. A read fails, and so does an implementation that does not run
    /// as `runs` says.
    pub fn recipe<'d>(&'d self, step: &'d StepArgs<'d>, payers: Payers<'d>, runs: Runs) -> Result<ApprovedRecipe<'d>> {
        match (runs, self.versions.runs()?) {
            (Runs::Execute, Runs::Execute) | (Runs::Direct, Runs::Direct) => Ok(()),
            (Runs::Execute, Runs::Direct) => Err(RegistryError::RunsDirect),
            (Runs::Direct, Runs::Execute) => Err(RegistryError::NotDirect),
        }?;

        let bumps = StatedBumps { implementation: step.bumps, builder: step.builder_bumps };
        let approved = self.versions.recipe(step.intent, payers, bumps)?;
        require!(!approved.recipe.interface().is_read(), RegistryError::WrongRecipeKind);

        Ok(approved)
    }
}

/// Each signer input is in `allowed` or looks new. The verifier calls a check with every account
/// unsigned, so `execute` checks the signer flags when the call runs.
pub fn check_signer_inputs(
    signer_inputs: &[SpecAddress],
    allowed: &[SpecAddress],
    find: impl Fn(&SpecAddress) -> Option<AccountView>,
) -> Result<()> {
    let new = |input: &SpecAddress| find(input).is_some_and(|view| FreshAccount::looks_new(&view).is_some());
    require!(signer_inputs.iter().all(|input| allowed.contains(input) || new(input)), RegistryError::UnexpectedSigner);

    Ok(())
}
