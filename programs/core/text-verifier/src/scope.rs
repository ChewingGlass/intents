//! The registry scope that governs the wallet, and its guard's accounts, at the start of the
//! remaining accounts of `Verify` and `BeginFlowStep`.

use anchor_lang::prelude::*;
use intents_inner_intent::{GuardCheck, ScopedCheck};
use intents_vector_text::accounts::{scope_guard, ScopeRoles};
use intents_vector_text::REGISTRY;

#[derive(Clone, Copy)]
pub struct ScopeAccounts<'a> {
    pub scope: &'a AccountView,
    /// The guard's program, config, counter and the wallet that it counts.
    pub guard: Option<&'a [AccountView; 4]>,
    pub remaining: &'a [AccountView],
}

impl<'a> ScopeAccounts<'a> {
    /// The scope at `address`, and the accounts of the guard that it names.
    pub fn read(address: &Address, accounts: &'a [AccountView]) -> Result<Self> {
        let (scope, remaining) = accounts.split_first().ok_or(ProgramError::NotEnoughAccountKeys)?;
        require!(scope.address() == address && scope.owned_by(&REGISTRY), ProgramError::InvalidAccountData);

        let Some(target) = scope_guard(&scope.try_borrow()?)? else {
            return Ok(Self { scope, guard: None, remaining });
        };

        let (guard, remaining) = remaining.split_first_chunk().ok_or(ProgramError::NotEnoughAccountKeys)?;
        let [program, config, counter, _wallet] = guard;
        require!(
            program.address().as_array() == &target.program.0
                && program.executable()
                && config.address().as_array() == &target.config.0
                && config.owned_by(program.address())
                && counter.owned_by(program.address())
                && counter.is_writable(),
            ProgramError::InvalidAccountData
        );

        Ok(Self { scope, guard: Some(guard), remaining })
    }

    #[inline]
    pub fn roles(&self) -> ScopeRoles {
        ScopeRoles {
            scope: Some(*self.scope.address()),
            guard: self.guard.map(|guard| guard.each_ref().map(|account| *account.address())),
        }
    }

    #[inline]
    pub fn check(&self, vector: &'a AccountView, sysvar: &'a AccountView) -> Option<ScopedCheck<'a>> {
        let guard = self.guard.map(|accounts| GuardCheck { accounts, vector, sysvar });

        Some(ScopedCheck { scope: self.scope, guard })
    }
}
