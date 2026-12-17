//! The guards of a segment. A begin call builds them from the guarded accounts as they are before
//! the span and writes them to the payer's intent scratch account. `end_intent` evaluates them
//! against the same accounts after the span.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_guards::{guarded_addresses, span_signers, Guard, GuardedAccount, Meta, SnapshotView};
use intents_spec::registry::scope::GuardedScratch;
use intents_spec::Address as SpecAddress;
use pinocchio::account::Ref;

use crate::error::RegistryError;
use crate::state::scratch::ScratchAccount;
use crate::state::{close, spec_address};

/// What the guards of one segment read before the span.
pub struct SegmentGuards<'v, 'a> {
    pub recipe: &'v Recipe<'a>,
    pub outputs: &'v [u8],
    /// Each account of the built instructions with its role, which the caller checked.
    pub named: &'v [Meta],
    /// The accounts that the span can change, which the caller checked against `named`.
    pub guarded: &'v [AccountView],
    pub rent_cap: u64,
}

impl SegmentGuards<'_, '_> {
    /// The guards' bytes. A caller builds them before the payer funds the scratch account, and
    /// `end_intent` returns that rent before it evaluates them, so no bound counts the rent.
    pub fn snapshot(&self) -> Result<Vec<u8>> {
        let data = self.guarded.iter().map(AccountView::try_borrow).collect::<core::result::Result<Vec<_>, _>>()?;
        let accounts: Vec<GuardedAccount<'_>> =
            self.guarded.iter().zip(&data).map(|(view, data)| guarded(view, data)).collect();
        let signers = span_signers(self.named.iter().copied(), self.recipe.payers().fee);
        let guard = Guard {
            recipe: self.recipe,
            outputs: self.outputs,
            accounts: &accounts,
            rent_cap: self.rent_cap,
            signers: &signers,
        };

        guard.snapshot().map_err(|error| {
            msg!("begin_intent: {:?}", error);
            RegistryError::AssertionsRefused.into()
        })
    }
}

/// Fails unless `guarded` holds the accounts that the built instructions can change, as
/// `guarded_addresses` orders them, and none when the intent turns its assertions off.
pub fn check_guarded(guarded: &[AccountView], named: &[Meta], fee_payer: &SpecAddress, assertions: bool) -> Result<()> {
    let expected = match assertions {
        true => guarded_addresses(named.iter().copied(), fee_payer),
        false => Vec::new(),
    };
    let passed: Vec<_> = guarded.iter().map(|view| spec_address(view.address())).collect();
    require!(passed == expected, RegistryError::WrongGuardedAccounts);

    Ok(())
}

/// Returns the scratch account's rent to `payer`, then evaluates its guards against `passed`, which
/// must hold each account that they name. An intent that turns its assertions off has no guards.
pub fn end_intent(payer: &AccountView, scratch: &ScratchAccount, passed: &[AccountView]) -> Result<()> {
    let bytes = scratch.guards()?.to_vec();
    let GuardedScratch { receipt, assertions } =
        GuardedScratch::parse(&bytes).map_err(|_| RegistryError::ScopeGuardUnavailable)?;
    let passed = match receipt {
        Some(receipt) => super::scope_guard::finish(receipt, scratch.account(), passed)?,
        None => passed,
    };
    let (mut view, mut recipient) = (*scratch.account(), *payer);
    close(&mut view, &mut recipient)?;

    if assertions.is_empty() {
        return Ok(());
    }

    evaluate(assertions, core::iter::once(payer).chain(passed))
}

fn evaluate<'v>(snapshot: &[u8], views: impl Iterator<Item = &'v AccountView> + Clone) -> Result<()> {
    let data = views.clone().map(AccountView::try_borrow).collect::<core::result::Result<Vec<Ref<'_, [u8]>>, _>>()?;
    let after: Vec<GuardedAccount<'_>> = views.zip(&data).map(|(view, data)| guarded(view, data)).collect();

    SnapshotView::parse(snapshot).and_then(|view| view.holds(&after)).map_err(|error| {
        msg!("end_intent: {:?}", error);
        RegistryError::PostconditionFailed.into()
    })
}

fn guarded<'d>(view: &AccountView, data: &'d [u8]) -> GuardedAccount<'d> {
    GuardedAccount {
        address: spec_address(view.address()),
        owner: spec_address(view.owner()),
        lamports: view.lamports(),
        data,
    }
}
