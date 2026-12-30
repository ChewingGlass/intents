//! The one CPI helper of the intent checks. A call with at most [`STACK_CPI_ACCOUNTS`] accounts
//! keeps its account lists on the stack, so the bump allocator, which never frees, holds nothing of it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::cpi::{invoke_signed_with_bounds, invoke_signed_with_slice, Signer};
use pinocchio::instruction::{InstructionAccount, InstructionView};

/// The most accounts that a CPI passes from the stack. Each account takes 80 bytes: a `CpiAccount`
/// of 56, an `InstructionAccount` of 16 and a reference of 8. So 40 accounts take 3,200 bytes of the
/// 4 KiB frame. A Kamino withdrawal passes 33.
const STACK_CPI_ACCOUNTS: usize = 40;

/// Most calls pass at most this many accounts. Each slot of the stack lists costs a few compute
/// units to fill before the call, so such a call uses shorter lists.
const SHORT_CPI_ACCOUNTS: usize = 16;

/// Fills the unused slots of the stack list. The call reads only the slots of its accounts.
const NO_ACCOUNT: InstructionAccount<'static> = InstructionAccount::readonly(&crate::ID);

/// An account of a CPI, with the role that the call gives it.
pub struct CpiAccount<'v> {
    pub view: &'v AccountView,
    pub meta: InstructionAccount<'v>,
}

/// Calls `program` with `data` and `accounts`, signed by `signers`.
pub fn invoke_signed<'v>(
    program: &Address,
    data: &[u8],
    accounts: impl Iterator<Item = CpiAccount<'v>>,
    signers: &[Signer],
) -> Result<()> {
    match accounts.size_hint() {
        (_, Some(len)) if len <= SHORT_CPI_ACCOUNTS => on_stack::<SHORT_CPI_ACCOUNTS>(program, data, accounts, signers),
        (_, Some(len)) if len <= STACK_CPI_ACCOUNTS => on_stack::<STACK_CPI_ACCOUNTS>(program, data, accounts, signers),
        (_, Some(_) | None) => on_heap(program, data, accounts, signers),
    }
}

#[inline(never)]
fn on_stack<'v, const SLOTS: usize>(
    program: &Address,
    data: &[u8],
    mut accounts: impl Iterator<Item = CpiAccount<'v>>,
    signers: &[Signer],
) -> Result<()> {
    let Some(first) = accounts.next() else { return on_heap(program, data, accounts, signers) };

    let mut views = [first.view; SLOTS];
    let mut metas = [NO_ACCOUNT; SLOTS];
    let mut len = 0usize;
    for ((meta, view), account) in metas.iter_mut().zip(&mut views).zip(core::iter::once(first).chain(&mut accounts)) {
        *meta = account.meta;
        *view = account.view;
        len = len.saturating_add(1);
    }

    require!(accounts.next().is_none(), ProgramError::InvalidArgument);

    let metas = metas.get(..len).ok_or(ProgramError::InvalidArgument)?;
    let views = views.get(..len).ok_or(ProgramError::InvalidArgument)?;
    let instruction = InstructionView { program_id: program, data, accounts: metas };

    invoke_signed_with_bounds::<SLOTS, &AccountView>(&instruction, views, signers)
}

fn on_heap<'v>(
    program: &Address,
    data: &[u8],
    accounts: impl Iterator<Item = CpiAccount<'v>>,
    signers: &[Signer],
) -> Result<()> {
    let (metas, views): (Vec<InstructionAccount<'_>>, Vec<&AccountView>) =
        accounts.map(|account| (account.meta, account.view)).unzip();
    let instruction = InstructionView { program_id: program, data, accounts: &metas };

    invoke_signed_with_slice(&instruction, &views, signers)
}
