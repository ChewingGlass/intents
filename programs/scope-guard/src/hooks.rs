use alloc::vec::Vec;

use anchor_lang::prelude::*;
use bytemuck::Zeroable;
use sdp_intents_spec::scope::{GuardReceiptV1, GuardedScratch};
use sdp_intents_spec::scratch::IntentScratch;
use sdp_intents_spec::wire::PodU64;
use sdp_intents_spec::REGISTRY_PROGRAM;

use crate::admin::{checked_config, now};
use crate::authenticate::authenticate_vector;
use crate::breaker;
use crate::holdings::{HoldingReader, Losses};
use crate::state::{address, CounterV1, Holding, MAX_TRACKED};

struct Hook<'a> {
    scratch: &'a AccountView,
    scope: &'a AccountView,
    config: &'a AccountView,
    counter: &'a AccountView,
    wallet: &'a AccountView,
    remaining: &'a [AccountView],
}

impl<'a> Hook<'a> {
    fn read(accounts: &'a [AccountView]) -> Result<Self> {
        let [scratch, scope, config, counter, wallet, remaining @ ..] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };
        require!(scratch.owner().as_ref() == REGISTRY_PROGRAM.0, ProgramError::InvalidAccountOwner);
        require!(counter.owned_by(&crate::ID), ProgramError::InvalidAccountOwner);
        require!(counter.is_writable(), ProgramError::InvalidArgument);

        Ok(Self { scratch, scope, config, counter, wallet, remaining })
    }

    fn receipt<'s>(&self, bytes: &'s [u8], tracked: &[AccountView]) -> Result<&'s GuardReceiptV1> {
        let scratch = IntentScratch::parse(bytes).map_err(|_| ProgramError::InvalidAccountData)?;
        require!(scratch.header.slot.get() == Clock::get()?.slot, ProgramError::InvalidAccountData);
        let guard = GuardedScratch::parse(scratch.guards).map_err(|_| ProgramError::InvalidAccountData)?;
        let receipt = guard.receipt.ok_or(ProgramError::InvalidAccountData)?;
        require!(receipt.program.0 == crate::ID.to_bytes(), ProgramError::IncorrectProgramId);
        require!(receipt.scope == address(self.scope), ProgramError::InvalidArgument);
        require!(receipt.config == address(self.config), ProgramError::InvalidArgument);
        require!(receipt.counter == address(self.counter), ProgramError::InvalidArgument);
        require!(receipt.wallet == address(self.wallet), ProgramError::InvalidArgument);
        require!(
            usize::from(receipt.accounts_count) == tracked.len() && tracked.len() < MAX_TRACKED,
            ProgramError::InvalidArgument
        );

        let keys: Vec<u8> = tracked.iter().flat_map(|view| view.address().to_bytes()).collect();
        require!(anchor_lang::sha256(&keys) == receipt.accounts_hash, ProgramError::InvalidArgument);

        Ok(receipt)
    }

    fn check_counter(&self, counter: &CounterV1) -> Result<()> {
        require!(
            counter.scope == address(self.scope) && counter.wallet == address(self.wallet),
            ProgramError::InvalidArgument
        );

        Ok(())
    }

    fn holding(&self, view: &AccountView, receipt: &GuardReceiptV1) -> Result<Holding> {
        if view.address() == self.counter.address() {
            return Ok(Holding::zeroed());
        }

        HoldingReader::read(view, &receipt.wallet)
    }
}

pub fn before(accounts: &[AccountView]) -> ProgramResult {
    let hook = Hook::read(accounts)?;
    let (tracked, [vector, sysvar]) = hook.remaining.split_last_chunk().ok_or(ProgramError::NotEnoughAccountKeys)?;
    let scratch = hook.scratch.try_borrow()?;
    let receipt = hook.receipt(&scratch, tracked)?;
    authenticate_vector(vector, sysvar, receipt)?;
    let config_bytes = hook.config.try_borrow()?;
    let config = checked_config(hook.scope, hook.config, &config_bytes)?;
    let mut counter = *hook.counter;
    let mut counter_bytes = counter.try_borrow_mut()?;
    let counter = CounterV1::parse_mut(&mut counter_bytes)?;
    hook.check_counter(counter)?;
    require!(counter.active == 0, ProgramError::AccountAlreadyInitialized);

    breaker::check_timing(config, counter, &receipt.claim, now()?)?;

    let views = core::iter::once(hook.wallet).chain(tracked);
    for (holding, view) in counter.holdings.iter_mut().zip(views) {
        *holding = hook.holding(view, receipt)?;
    }

    counter.count = receipt.accounts_count;
    counter.scratch = address(hook.scratch);
    counter.slot = PodU64::new(Clock::get()?.slot);
    counter.config = *config;
    counter.active = 1;

    Ok(())
}

pub fn after(accounts: &[AccountView]) -> ProgramResult {
    let hook = Hook::read(accounts)?;
    let scratch = hook.scratch.try_borrow()?;
    let receipt = hook.receipt(&scratch, hook.remaining)?;
    let mut counter = *hook.counter;
    let mut data = counter.try_borrow_mut()?;
    let counter = CounterV1::parse_mut(&mut data)?;
    hook.check_counter(counter)?;
    require!(counter.active == 1 && counter.scratch == address(hook.scratch), ProgramError::UninitializedAccount);
    require!(
        counter.slot.get() == Clock::get()?.slot && counter.count == receipt.accounts_count,
        ProgramError::InvalidAccountData
    );

    let mut losses = Losses::new(receipt.claim.declared_outflow.get());
    let views = core::iter::once(hook.wallet).chain(hook.remaining);
    for (before, view) in counter.holdings.iter().zip(views) {
        let after = hook.holding(view, receipt)?;
        losses.track(before, &after)?;
    }

    let now = now()?;
    breaker::charge(&counter.config, &mut counter.debts, &losses, now)?;
    breaker::complete(counter, &receipt.claim, now)?;
    counter.active = 0;

    Ok(())
}
