//! The accounts of the registry's hooks. The registry writes a receipt to its scratch before it calls
//! a hook. The receipt binds the scope, the config, the counter, the wallet and the tracked accounts
//! to the span.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::TryAccounts;
use bytemuck::Zeroable;
use intents_spec::registry::scope::{GuardReceiptV1, GuardedScratch};
use intents_spec::registry::scratch::IntentScratch;

use crate::holdings::HoldingReader;
use crate::state::{address, Holding, MAX_TRACKED};

/// A hook's declared accounts, and the accounts after them.
pub struct Hook<'a, T> {
    pub accounts: T,
    pub remaining: &'a [AccountView],
}

impl<'a, T: TryAccounts> Hook<'a, T> {
    pub fn load(program_id: &Address, views: &'a [AccountView]) -> Result<Self> {
        let (declared, remaining) = views.split_at_checked(T::HEADER_SIZE).ok_or(ProgramError::NotEnoughAccountKeys)?;
        let (accounts, _, _) = T::try_accounts(program_id, declared, &[])?;

        Ok(Self { accounts, remaining })
    }
}

/// The accounts that the receipt names.
pub struct ReceiptAccounts {
    pub scope: AccountView,
    pub config: AccountView,
    pub counter: AccountView,
    pub wallet: AccountView,
}

impl ReceiptAccounts {
    /// The receipt in the scratch of this slot, which names these accounts and `tracked`.
    pub fn receipt<'s>(&self, scratch: &'s [u8], tracked: &[AccountView]) -> Result<&'s GuardReceiptV1> {
        let scratch = IntentScratch::parse(scratch).map_err(|_| ProgramError::InvalidAccountData)?;
        require!(scratch.header.slot.get() == Clock::get()?.slot, ProgramError::InvalidAccountData);
        let guard = GuardedScratch::parse(scratch.guards).map_err(|_| ProgramError::InvalidAccountData)?;
        let receipt = guard.receipt.ok_or(ProgramError::InvalidAccountData)?;
        require!(receipt.program.0 == crate::ID.to_bytes(), ProgramError::IncorrectProgramId);
        require!(receipt.scope == address(&self.scope), ProgramError::InvalidArgument);
        require!(receipt.config == address(&self.config), ProgramError::InvalidArgument);
        require!(receipt.counter == address(&self.counter), ProgramError::InvalidArgument);
        require!(receipt.wallet == address(&self.wallet), ProgramError::InvalidArgument);
        require!(
            usize::from(receipt.accounts_count) == tracked.len() && tracked.len() < MAX_TRACKED,
            ProgramError::InvalidArgument
        );

        let keys: Vec<u8> = tracked.iter().flat_map(|view| view.address().to_bytes()).collect();
        require!(anchor_lang::sha256(&keys) == receipt.accounts_hash, ProgramError::InvalidArgument);

        Ok(receipt)
    }

    /// The holding of `receipt.wallet` in `view`. The counter holds none of the wallet's value.
    pub fn holding(&self, view: &AccountView, receipt: &GuardReceiptV1) -> Result<Holding> {
        if view.address() == self.counter.address() {
            return Ok(Holding::zeroed());
        }

        HoldingReader::read(view, &receipt.wallet)
    }
}
