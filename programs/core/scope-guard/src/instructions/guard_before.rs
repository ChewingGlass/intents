use anchor_lang::prelude::*;
use intents_spec::wire::PodU64;
use intents_spec::REGISTRY_PROGRAM;

use crate::authenticate::authenticate_vector;
use crate::breaker;
use crate::clock::now;
use crate::hook::ReceiptAccounts;
use crate::state::{address, ConfigV1, CounterV1};

const REGISTRY: Address = Address::new_from_array(REGISTRY_PROGRAM.0);

/// The registry's hook before a guarded span. It records the holdings of the wallet and checks the
/// delay and cooldown of the interface. The tracked accounts, the Vector account and the
/// instructions sysvar follow these accounts.
#[derive(Accounts)]
pub struct GuardBefore {
    #[account(owner = REGISTRY @ ProgramError::InvalidAccountOwner)]
    pub scratch: UncheckedAccount,
    #[account(address = config.scope_address() @ ProgramError::InvalidArgument)]
    pub scope: UncheckedAccount,
    #[account(constraint = config.is_valid() @ ProgramError::InvalidAccountData)]
    pub config: Account<ConfigV1>,
    #[account(
        mut,
        constraint = counter.is_valid() @ ProgramError::InvalidAccountData,
        constraint = counter.scope_address() == *scope.address() @ ProgramError::InvalidArgument,
        constraint = counter.active == 0 @ ProgramError::AccountAlreadyInitialized
    )]
    pub counter: Account<CounterV1>,
    #[account(address = counter.wallet_address() @ ProgramError::InvalidArgument)]
    pub wallet: UncheckedAccount,
}

pub(crate) fn guard_before(accounts: &mut GuardBefore, remaining: &[AccountView]) -> Result<()> {
    let (tracked, [vector, sysvar]) = remaining.split_last_chunk().ok_or(ProgramError::NotEnoughAccountKeys)?;
    let named = ReceiptAccounts {
        scope: *accounts.scope,
        config: *accounts.config.account(),
        counter: *accounts.counter.account(),
        wallet: *accounts.wallet,
    };
    let scratch = accounts.scratch.try_borrow()?;
    let receipt = named.receipt(&scratch, tracked)?;
    authenticate_vector(vector, sysvar, receipt)?;

    let config = &*accounts.config;
    let counter = &mut *accounts.counter;
    breaker::check_timing(config, counter, &receipt.claim, now()?)?;

    let views = core::iter::once(&named.wallet).chain(tracked);
    for (holding, view) in counter.holdings.iter_mut().zip(views) {
        *holding = named.holding(view, receipt)?;
    }

    counter.count = receipt.accounts_count;
    counter.scratch = address(&accounts.scratch);
    counter.slot = PodU64::new(Clock::get()?.slot);
    counter.config = *config;
    counter.active = 1;

    Ok(())
}
