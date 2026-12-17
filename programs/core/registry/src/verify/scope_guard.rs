use alloc::{boxed::Box, vec::Vec};

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_guards::{guarded_addresses, Meta};
use intents_spec::registry::scope::{
    GuardIntentV1, GuardReceiptV1, GuardTarget, GUARD_AFTER, GUARD_BEFORE, SCOPE_VERSION,
};
use intents_spec::wire::{PodU64, Reserved};
use intents_spec::Address as SpecAddress;
use pinocchio::cpi::invoke_signed_with_slice;
use pinocchio::instruction::{InstructionAccount, InstructionView};

use super::nested::SignedText;
use crate::error::RegistryError;
use crate::state::spec_address;

pub struct GuardStart<'a> {
    pub receipt: GuardReceiptV1,
    inputs: GuardInputs<'a>,
    tracked: Vec<AccountView>,
    proof: [&'a AccountView; 2],
}

pub struct GuardInputs<'a> {
    program: &'a AccountView,
    scope: &'a AccountView,
    config: &'a AccountView,
    counter: &'a AccountView,
    wallet: &'a AccountView,
}

/// The remaining accounts, and the scope guard's accounts that end them when the scope has a guard.
pub struct GuardSpan<'a> {
    pub remaining: &'a [AccountView],
    guard: Option<GuardAccounts<'a>>,
}

/// The scope guard's accounts, and the two accounts that prove the guard's subject.
struct GuardAccounts<'a> {
    inputs: GuardInputs<'a>,
    proof: [&'a AccountView; 2],
}

impl<'a> GuardSpan<'a> {
    pub fn split(
        passed: &'a [AccountView],
        guard: Option<GuardTarget>,
        scope: Option<&'a AccountView>,
        signed: Option<&SignedText>,
    ) -> Result<Self> {
        let Some(guard) = guard else { return Ok(Self { remaining: passed, guard: None }) };
        let signed = signed.ok_or(RegistryError::ScopeGuardUnavailable)?;
        let scope = scope.ok_or(RegistryError::InvalidScope)?;
        let (remaining, accounts) = passed.split_last_chunk().ok_or(RegistryError::ScopeGuardUnavailable)?;
        let [program, config, counter, wallet, subject, proof] = accounts;
        let inputs = GuardInputs { program, config, counter, wallet, scope };
        require!(spec_address(program.address()) == guard.program, RegistryError::ScopeGuardUnavailable);
        require!(spec_address(config.address()) == guard.config, RegistryError::ScopeGuardUnavailable);
        require!(*wallet.address() == signed.label_owner, RegistryError::ScopeGuardUnavailable);
        inputs.validate()?;

        Ok(Self { remaining, guard: Some(GuardAccounts { inputs, proof: [subject, proof] }) })
    }

    pub fn inputs(&self) -> Option<&GuardInputs<'a>> {
        self.guard.as_ref().map(|guard| &guard.inputs)
    }

    /// The guard's start for the checked span, or `None` when the scope has no guard or the check
    /// tracks no accounts for it.
    pub fn start(
        self,
        recipe: &Recipe<'_>,
        intent: &[u8],
        declared_outflow: Option<u64>,
        tracked: Option<Vec<AccountView>>,
    ) -> Result<Option<Box<GuardStart<'a>>>> {
        let (Some(guard), Some(tracked)) = (self.guard, tracked) else { return Ok(None) };

        guard.inputs.for_span(recipe, intent, declared_outflow, tracked, guard.proof).map(Some)
    }
}

impl<'a> GuardInputs<'a> {
    #[inline(never)]
    fn for_span(
        self,
        recipe: &Recipe<'_>,
        intent: &[u8],
        declared_outflow: Option<u64>,
        tracked: Vec<AccountView>,
        proof: [&'a AccountView; 2],
    ) -> Result<Box<GuardStart<'a>>> {
        let claim = GuardIntentV1 {
            version: SCOPE_VERSION,
            reserved: Reserved::ZERO,
            digest: anchor_lang::sha256(intent),
            interface: *recipe.interface().id(),
            implementation: *recipe.implementation().id(),
            declared_outflow: PodU64::new(declared_outflow.unwrap_or_default()),
        };
        let receipt = GuardReceiptV1 {
            claim,
            scope: spec_address(self.scope.address()),
            program: spec_address(self.program.address()),
            config: spec_address(self.config.address()),
            counter: spec_address(self.counter.address()),
            wallet: spec_address(self.wallet.address()),
            accounts_hash: accounts_hash(&tracked),
            accounts_count: u8::try_from(tracked.len()).map_err(|_| RegistryError::ScopeGuardUnavailable)?,
            reserved: Reserved::ZERO,
        };

        Ok(Box::new(GuardStart { receipt, inputs: self, tracked, proof }))
    }

    pub fn tracked(&self, named: &[Meta], passed: &[AccountView], fee_payer: &SpecAddress) -> Result<Vec<AccountView>> {
        guarded_addresses(named.iter().copied(), fee_payer)
            .into_iter()
            .filter(|address| address != fee_payer && address.0 != self.wallet.address().to_bytes())
            .map(|address| {
                passed
                    .iter()
                    .find(|view| view.address().as_ref() == address.0)
                    .copied()
                    .ok_or(RegistryError::ScopeGuardUnavailable.into())
            })
            .collect()
    }

    fn validate(&self) -> Result<()> {
        require!(
            self.program.address() != &crate::ID && self.program.executable(),
            RegistryError::ScopeGuardUnavailable
        );
        require!(
            self.config.owned_by(self.program.address()) && self.counter.owned_by(self.program.address()),
            RegistryError::ScopeGuardUnavailable
        );
        require!(
            self.counter.is_writable() && self.counter.address() != self.config.address(),
            RegistryError::ScopeGuardUnavailable
        );

        Ok(())
    }

    fn invoke(
        &self,
        call: &[u8],
        scratch: &AccountView,
        tracked: &[AccountView],
        proof: &[&AccountView],
    ) -> Result<()> {
        let accounts: Vec<_> = [scratch, self.scope, self.config, self.counter, self.wallet]
            .into_iter()
            .chain(tracked)
            .chain(proof.iter().copied())
            .copied()
            .collect();
        let metas: Vec<_> = accounts
            .iter()
            .map(|view| InstructionAccount::new(view.address(), view.address() == self.counter.address(), false))
            .collect();
        let instruction = InstructionView { program_id: self.program.address(), accounts: &metas, data: call };

        invoke_signed_with_slice(&instruction, &accounts, &[])
    }
}

impl GuardStart<'_> {
    pub fn begin(&self, scratch: &AccountView) -> Result<()> {
        self.inputs.invoke(&GUARD_BEFORE, scratch, &self.tracked, &self.proof)
    }
}

pub fn finish<'a>(
    receipt: &GuardReceiptV1,
    scratch: &AccountView,
    passed: &'a [AccountView],
) -> Result<&'a [AccountView]> {
    let count = usize::from(receipt.accounts_count);
    let prefix = passed.len().checked_sub(count).ok_or(RegistryError::ScopeGuardUnavailable)?;
    let (prefix, tracked) = passed.split_at(prefix);
    let (ordinary, guard) = prefix.split_last_chunk().ok_or(RegistryError::ScopeGuardUnavailable)?;
    let [program, config, counter, wallet, scope] = guard;
    let inputs = GuardInputs { program, config, counter, wallet, scope };
    inputs.validate()?;
    let keys = guard.iter().map(|view| spec_address(view.address()));
    require!(
        keys.eq([receipt.program, receipt.config, receipt.counter, receipt.wallet, receipt.scope])
            && accounts_hash(tracked) == receipt.accounts_hash,
        RegistryError::ScopeGuardUnavailable
    );
    inputs.invoke(&GUARD_AFTER, scratch, tracked, &[])?;

    Ok(ordinary)
}

fn accounts_hash(views: &[AccountView]) -> [u8; 32] {
    let addresses: Vec<u8> = views.iter().flat_map(|view| view.address().to_bytes()).collect();

    anchor_lang::sha256(&addresses)
}
