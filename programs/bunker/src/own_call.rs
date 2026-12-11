//! A call of the bunker itself that an admin intent holds (`admin.rs`). `execute` holds the bunker's
//! account as a `Slab`, so a plain invoke refuses the account while that borrow lives. The call goes
//! through the `Slab`'s own CPI handle instead, which lends the account to the call. After the call
//! the `Slab` checks the account again, because the call can resize it.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::{CpiHandle, ToCpiAccounts};
use pinocchio::instruction::InstructionAccount;
use sdp_intents_inner_intent::OwnCall;

use crate::state::{ApprovedVault, Bunker};
use crate::BunkerError;

/// Invokes `call` as the vault. The bunker's account takes its handle from `bunker`, so the call
/// can name it at most once and never as a signer.
pub(crate) fn invoke(bunker: &mut Bunker, vault: &ApprovedVault, mut call: OwnCall<'_>) -> Result<()> {
    let address = *bunker.address();
    let named_bunker = call.accounts.iter().filter(|account| account.view.address() == &address).count();
    require!(named_bunker <= 1, BunkerError::WrongAccount);

    let mut bunker_handle = Some(bunker.try_cpi_handle_mut()?);
    let handles = call
        .accounts
        .iter_mut()
        .map(|account| {
            if account.view.address() == &address {
                require!(!account.signer, BunkerError::WrongAccount);
                let handle = bunker_handle.take().ok_or(BunkerError::WrongAccount)?;

                return Ok(match account.writable {
                    true => CpiHandle::from(handle),
                    false => handle.into_readonly(),
                });
            }

            let handle = match account.writable {
                true => CpiHandle::writable(&mut account.view),
                false => CpiHandle::readonly(&account.view),
            };

            Ok(match account.signer {
                true => handle.as_signer(),
                false => handle,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    let seeds = vault.signer_seeds();
    let signer = [seeds.as_slice()];
    CpiContext::new_with_signer(&crate::ID, NoAccounts, &signer).with_remaining_accounts(handles).invoke(call.data)?;

    bunker.revalidate_after_cpi()
}

/// The call's accounts all come as remaining accounts, in the call's order.
struct NoAccounts;

impl<'a> ToCpiAccounts<'a> for NoAccounts {
    fn to_instruction_accounts(&self) -> Vec<InstructionAccount<'a>> {
        Vec::new()
    }

    fn to_cpi_handles(&self) -> Vec<CpiHandle<'a>> {
        Vec::new()
    }

    fn optional_account_sentinel_flags(&self) -> Vec<bool> {
        Vec::new()
    }
}
