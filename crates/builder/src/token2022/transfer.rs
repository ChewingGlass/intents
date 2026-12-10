//! A Token-2022 `transferChecked` from an owner's ATA to another owner's ATA, with what the mint's
//! extensions need.

use alloc::vec::Vec;

use pinocchio::address::Address;

use super::hook::{hook_accounts, AccountBytes, HookTransfer};
use super::preconditions::{self, CreatedDestination, Destination, TransferAccounts};
use super::refusal::Stop;
use crate::programs::TOKEN_2022;
use crate::token::TransferChecked;
use crate::{Build, BuildError};

/// Adds the instructions of the transfer: an idempotent create of the destination ATA, the memo, and
/// `transferChecked` with the accounts of the mint's transfer hook. It adds nothing when it asks
/// for hook accounts.
///
/// The create comes whether or not the destination exists. Anyone can create it, so a create only
/// when it is missing would change the build between a proposal and its execution.
///
/// The memo comes right before the transfer, because a destination that requires memos reads the
/// instruction before the transfer. The memo has no signer.
pub fn transfer_checked<'a: 'v, 'v>(
    build: &mut Build<'a>,
    accounts: &TransferAccounts<'v>,
    amount: u64,
    memo: Option<&str>,
) -> Result<(), Stop> {
    let mint = accounts.mint.address();
    let to = accounts.to.address();

    let source = build.associated_token_address(accounts.from.address(), mint, &TOKEN_2022)?;
    check_address(accounts.source.address(), &source)?;

    let preconditions = preconditions::check(accounts, amount, memo.is_some())?;
    let created = CreatedDestination::new(mint, to);
    let destination_bytes = match preconditions.destination {
        Destination::Create => AccountBytes::Projected(created.bytes()),
        Destination::Exists => AccountBytes::Chain(accounts.destination),
    };

    let extra_accounts = match &preconditions.hook_program {
        Some(program) => {
            let hook_transfer = HookTransfer {
                source: accounts.source,
                mint: accounts.mint,
                destination: accounts.destination,
                destination_bytes,
                authority: accounts.from,
                amount,
            };

            match hook_accounts(build, &hook_transfer, program)? {
                Some(metas) => metas,
                None => return Ok(()),
            }
        }
        None => Vec::new(),
    };

    let destination = build.create_associated_token_account_idempotent(to, mint, &TOKEN_2022)?;
    check_address(accounts.destination.address(), &destination)?;

    if let Some(memo) = memo {
        build.memo(&[], memo.as_bytes())?;
    }

    build.transfer_checked(&TransferChecked {
        token_program: &TOKEN_2022,
        source: accounts.source.address(),
        mint,
        destination: accounts.destination.address(),
        authority: accounts.from.address(),
        amount,
        decimals: preconditions.decimals,
        extra_accounts: &extra_accounts,
    })?;

    Ok(())
}

/// The implementation derives the source and the destination, so another account is a caller error.
fn check_address(given: &Address, derived: &Address) -> Result<(), BuildError> {
    if derived != given {
        return Err(BuildError::WrongAccounts);
    }

    Ok(())
}
