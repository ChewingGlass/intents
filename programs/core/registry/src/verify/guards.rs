//! The guards of a step. `execute` snapshots them before the step's calls and evaluates them after.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_guards::{span_signers, Guard, GuardedAccount, Meta, Snapshot};
use pinocchio::account::Ref;

use crate::error::RegistryError;
use crate::state::spec_address;

/// The guards, from the accounts before the calls. `named` holds each account of the built
/// instructions with its role, and `changeable` holds the accounts that the calls can change.
pub(super) fn snapshot(
    recipe: &Recipe<'_>,
    outputs: &[u8],
    named: &[Meta],
    changeable: &[AccountView],
    rent_cap: u64,
) -> Result<Snapshot> {
    #[allow(clippy::disallowed_methods, reason = "a guard reads an account of any program")]
    let data = changeable.iter().map(AccountView::try_borrow).collect::<core::result::Result<Vec<_>, _>>()?;
    let accounts: Vec<GuardedAccount<'_>> =
        changeable.iter().zip(&data).map(|(view, data)| guarded(view, data)).collect();
    let signers = span_signers(named.iter().copied(), recipe.payers().fee);
    let guard = Guard { recipe, outputs, accounts: &accounts, rent_cap, signers: &signers };

    guard.snapshot().map_err(|error| {
        msg!("guards: {:?}", error);
        RegistryError::AssertionsRefused.into()
    })
}

/// Evaluates the guards of `snapshot` against `views`, which must hold each account that they name.
pub(super) fn evaluate<'v>(snapshot: &Snapshot, views: impl Iterator<Item = &'v AccountView> + Clone) -> Result<()> {
    #[allow(clippy::disallowed_methods, reason = "a guard reads an account of any program")]
    let data = views.clone().map(AccountView::try_borrow).collect::<core::result::Result<Vec<Ref<'_, [u8]>>, _>>()?;
    let after: Vec<GuardedAccount<'_>> = views.zip(&data).map(|(view, data)| guarded(view, data)).collect();

    snapshot.holds(&after).map_err(|error| {
        msg!("postcondition: {:?}", error);
        RegistryError::PostconditionFailed.into()
    })
}

pub(super) fn guarded<'d>(view: &AccountView, data: &'d [u8]) -> GuardedAccount<'d> {
    GuardedAccount {
        address: spec_address(view.address()),
        #[allow(clippy::disallowed_methods, reason = "a guard records the owner of an account of any program")]
        owner: spec_address(view.owner()),
        // allow-account-check: a guard reads an account of any program
        lamports: view.lamports(),
        data,
    }
}
