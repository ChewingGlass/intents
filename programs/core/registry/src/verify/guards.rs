//! The guards of a step. `execute` snapshots them before the step's calls and evaluates them after.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_guards::{span_signers, Guard, GuardedAccount, NamedAccount, Snapshot};
use pinocchio::account::Ref;

use crate::error::RegistryError;
use crate::state::spec_address_ref;
use crate::verify::collect_sized;
use crate::verify::registry::ResolvedRecipe;

/// The state of the accounts of a step, which stays borrowed until the value drops.
pub(super) struct BorrowedAccounts<'v> {
    views: &'v [AccountView],
    data: Vec<Ref<'v, [u8]>>,
}

impl<'v> BorrowedAccounts<'v> {
    pub fn of(views: &'v [AccountView]) -> Result<Self> {
        #[allow(clippy::disallowed_methods, reason = "a guard reads an account of any program")]
        let data = collect_sized(views.iter().map(AccountView::try_borrow))?;

        Ok(Self { views, data })
    }

    pub fn guarded(&self) -> Vec<GuardedAccount<'_>> {
        self.views.iter().zip(&self.data).map(|(view, data)| guarded(view, data)).collect()
    }
}

/// The guards, from the accounts before the calls. `named` holds each account of the built
/// instructions with its role, and `changeable` holds the accounts that the calls can change.
pub(super) fn snapshot<N: NamedAccount>(
    resolved: &ResolvedRecipe<'_>,
    outputs: &[u8],
    named: impl IntoIterator<Item = N>,
    changeable: &[AccountView],
    rent_cap: u64,
) -> Result<Snapshot> {
    let borrowed = BorrowedAccounts::of(changeable)?;
    let accounts = borrowed.guarded();
    let recipe = resolved.recipe();
    let signers = span_signers(named, recipe.payers().fee);
    let signer_inputs = resolved.signers();
    let guard = Guard { recipe, outputs, accounts: &accounts, rent_cap, signers: &signers, signer_inputs };

    guard.snapshot().map_err(|error| {
        msg!("guards: {:?}", error);
        RegistryError::AssertionsRefused.into()
    })
}

/// Evaluates the guards of `snapshot` against `after`, which must start with the accounts of the
/// snapshot in its order.
pub(super) fn evaluate(snapshot: &Snapshot, after: &[GuardedAccount<'_>]) -> Result<()> {
    snapshot.holds(after).map_err(|error| {
        msg!("postcondition: {:?}", error);
        RegistryError::PostconditionFailed.into()
    })
}

pub(super) fn guarded<'d>(view: &'d AccountView, data: &'d [u8]) -> GuardedAccount<'d> {
    GuardedAccount {
        address: spec_address_ref(view.address()),
        #[allow(clippy::disallowed_methods, reason = "a guard records the owner of an account of any program")]
        owner: spec_address_ref(view.owner()),
        // allow-account-check: a guard reads an account of any program
        lamports: view.lamports(),
        data,
    }
}
