//! The guards of a segment. `verify_intent`, or a check that a program calls before it runs an
//! intent, builds them from the guarded accounts as they are before the span and writes them to the
//! payer's snapshot. `assert_intent` evaluates them against the same accounts after the span.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::account::Ref;
use sdp_intents_engine::Recipe;
use sdp_intents_guards::{span_signers, Guard, GuardedAccount, Meta, SnapshotView};

use crate::error::RegistryError;
use crate::state::snapshot::SnapshotAccount;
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
    /// The snapshot's bytes. A caller builds them before the payer funds the snapshot, and
    /// `assert_intent` returns that rent before it evaluates them, so no bound counts the rent.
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

        guard.snapshot().and_then(|snapshot| snapshot.encode()).map_err(|error| {
            msg!("verify_intent: {}", error);
            RegistryError::AssertionsRefused.into()
        })
    }
}

/// Returns the snapshot's rent to `payer`, then evaluates the snapshot against `passed`, which must
/// hold each account that it names.
pub fn assert_intent(payer: &AccountView, snapshot: &SnapshotAccount, passed: &[AccountView]) -> Result<()> {
    let bytes = snapshot.snapshot()?.to_vec();
    let (mut view, mut recipient) = (*snapshot.account(), *payer);
    close(&mut view, &mut recipient)?;

    evaluate(&bytes, core::iter::once(payer).chain(passed))
}

/// Evaluates guards that a check returned to its calling program, which passes them back. A caller
/// that passes other bytes changes only its own check.
pub fn assert_guards(snapshot: &[u8], passed: &[AccountView]) -> Result<()> {
    evaluate(snapshot, passed.iter())
}

fn evaluate<'v>(snapshot: &[u8], views: impl Iterator<Item = &'v AccountView> + Clone) -> Result<()> {
    let data = views.clone().map(AccountView::try_borrow).collect::<core::result::Result<Vec<Ref<'_, [u8]>>, _>>()?;
    let after: Vec<GuardedAccount<'_>> = views.zip(&data).map(|(view, data)| guarded(view, data)).collect();

    SnapshotView::parse(snapshot).and_then(|view| view.holds(&after)).map_err(|error| {
        msg!("assert_intent: {}", error);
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
