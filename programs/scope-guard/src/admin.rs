use anchor_lang::prelude::*;
use bytemuck::{bytes_of, try_from_bytes_mut};
use sdp_intents_spec::scope::{GuardTarget, ScopeLock, GUARD_CONFIG_SEED, GUARD_COUNTER_SEED};
use sdp_intents_spec::Address as SpecAddress;

use crate::state::{
    address, config_address, counter_address, registry_scope, ConfigV1, CounterV1, CONFIG_LEN, CONFIG_TAG, COUNTER_LEN,
    COUNTER_TAG, MAX_SCHEDULE_WINDOW_SECONDS, VERSION,
};

pub fn configure(accounts: &[AccountView], data: &[u8]) -> ProgramResult {
    let [authority, scope, config, system] = accounts else { return Err(ProgramError::NotEnoughAccountKeys) };
    require!(authority.is_signer(), ProgramError::MissingRequiredSignature);
    require!(system.address() == &anchor_lang::system_program::ID, ProgramError::IncorrectProgramId);
    let next = ConfigV1::parse(data)?;
    let scope_data = scope.try_borrow()?;
    let parsed = registry_scope(scope, &scope_data)?;
    require!(address(authority) == parsed.header.authority, ProgramError::MissingRequiredSignature);
    require!(next.scope == address(scope), ProgramError::InvalidArgument);
    next.validate()?;

    let (key, bump) = config_address(scope.address());
    require!(config.address() == &key, ProgramError::InvalidSeeds);
    let lock = parsed.header.lock().map_err(|_| ProgramError::InvalidAccountData)?;
    require!(lock != ScopeLock::Frozen, ProgramError::Immutable);
    let mut view = *config;
    if config.owned_by(&crate::ID) {
        let old_data = config.try_borrow()?;
        let old = read_config(&old_data)?;
        require!(lock == ScopeLock::Editable || next.no_wider_than(old)?, ProgramError::Immutable);
    } else {
        let guard = parsed.header.guard().map_err(|_| ProgramError::InvalidAccountData)?;
        require!(may_create_config(lock, guard, &address(config)), ProgramError::Immutable);
        let seeds = [GUARD_CONFIG_SEED, scope.address().as_ref(), &[bump]];
        anchor_lang::create_account_signed(authority, config, CONFIG_LEN, &crate::ID, &seeds)?;
    }

    let mut held = view.try_borrow_mut()?;
    let (tag, bytes) = held.split_at_mut_checked(8).ok_or(ProgramError::InvalidAccountData)?;
    tag.copy_from_slice(CONFIG_TAG);
    bytes.copy_from_slice(bytes_of(next));

    Ok(())
}

/// A scope that names this config as its guard refuses every span while the config is missing. Under
/// `narrowOnly`, creating the config then widens the scope, so only a scope that names no such guard
/// yet can have it created. The authority creates the config before `scope.setGuard`.
fn may_create_config(lock: ScopeLock, guard: Option<GuardTarget>, config: &SpecAddress) -> bool {
    match lock {
        ScopeLock::Editable => true,
        ScopeLock::NarrowOnly => !guard.is_some_and(|target| target.config == *config),
        ScopeLock::Frozen => false,
    }
}

pub fn register(accounts: &[AccountView]) -> ProgramResult {
    let [payer, scope, config, wallet, counter, system] = accounts else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    require!(payer.is_signer(), ProgramError::MissingRequiredSignature);
    require!(system.address() == &anchor_lang::system_program::ID, ProgramError::IncorrectProgramId);
    let scope_data = scope.try_borrow()?;
    registry_scope(scope, &scope_data)?;
    let config_data = config.try_borrow()?;
    checked_config(scope, config, &config_data)?;

    let (key, bump) = counter_address(scope.address(), wallet.address());
    require!(counter.address() == &key, ProgramError::InvalidSeeds);
    require!(!counter.owned_by(&crate::ID), ProgramError::AccountAlreadyInitialized);
    let seeds = [GUARD_COUNTER_SEED, scope.address().as_ref(), wallet.address().as_ref(), &[bump]];
    anchor_lang::create_account_signed(payer, counter, COUNTER_LEN, &crate::ID, &seeds)?;

    let mut view = *counter;
    let mut data = view.try_borrow_mut()?;
    let (tag, bytes) = data.split_at_mut_checked(8).ok_or(ProgramError::InvalidAccountData)?;
    tag.copy_from_slice(COUNTER_TAG);
    let state: &mut CounterV1 = try_from_bytes_mut(bytes).map_err(|_| ProgramError::InvalidAccountData)?;
    state.version = VERSION;
    state.scope = address(scope);
    state.wallet = address(wallet);

    Ok(())
}

struct ScheduleRequest {
    key: [u8; 32],
    window_seconds: u32,
}

impl ScheduleRequest {
    fn parse(data: &[u8]) -> Result<Self> {
        let (key, rest) = data.split_first_chunk().ok_or(ProgramError::InvalidInstructionData)?;
        let window_seconds = match rest {
            [] => MAX_SCHEDULE_WINDOW_SECONDS,
            window => {
                u32::from_le_bytes(<[u8; 4]>::try_from(window).map_err(|_| ProgramError::InvalidInstructionData)?)
            }
        };
        require!(*key != [0; 32], ProgramError::InvalidArgument);
        require!((1..=MAX_SCHEDULE_WINDOW_SECONDS).contains(&window_seconds), ProgramError::InvalidArgument);

        Ok(Self { key: *key, window_seconds })
    }
}

pub fn schedule(accounts: &[AccountView], data: &[u8]) -> ProgramResult {
    let [wallet, scope, counter] = accounts else { return Err(ProgramError::NotEnoughAccountKeys) };
    require!(wallet.is_signer(), ProgramError::MissingRequiredSignature);
    require!(counter.owned_by(&crate::ID), ProgramError::InvalidAccountOwner);
    let request = ScheduleRequest::parse(data)?;
    let mut view = *counter;
    let mut data = view.try_borrow_mut()?;
    let state = CounterV1::parse_mut(&mut data)?;
    require!(state.scope == address(scope) && state.wallet == address(wallet), ProgramError::InvalidArgument);

    state.schedule(request.key, now()?, request.window_seconds)
}

pub fn cancel(accounts: &[AccountView], digest: &[u8]) -> ProgramResult {
    let [authority, scope, counter] = accounts else { return Err(ProgramError::NotEnoughAccountKeys) };
    require!(authority.is_signer(), ProgramError::MissingRequiredSignature);
    require!(counter.owned_by(&crate::ID), ProgramError::InvalidAccountOwner);
    let key = <[u8; 32]>::try_from(digest).map_err(|_| ProgramError::InvalidInstructionData)?;
    let scope_data = scope.try_borrow()?;
    let parsed = registry_scope(scope, &scope_data)?;
    require!(address(authority) == parsed.header.authority, ProgramError::MissingRequiredSignature);
    let mut view = *counter;
    let mut data = view.try_borrow_mut()?;
    let state = CounterV1::parse_mut(&mut data)?;
    require!(state.scope == address(scope), ProgramError::InvalidArgument);
    require!(key != [0; 32], ProgramError::InvalidArgument);

    state.cancel(&key)
}

pub fn checked_config<'a>(scope: &AccountView, config: &AccountView, data: &'a [u8]) -> Result<&'a ConfigV1> {
    require!(config.owned_by(&crate::ID), ProgramError::InvalidAccountOwner);
    let config = read_config(data)?;
    require!(config.scope == address(scope), ProgramError::InvalidArgument);

    Ok(config)
}

fn read_config(bytes: &[u8]) -> Result<&ConfigV1> {
    ConfigV1::parse(bytes.strip_prefix(CONFIG_TAG).ok_or(ProgramError::InvalidAccountData)?)
}

pub fn now() -> Result<u64> {
    u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| ProgramError::InvalidAccountData)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: SpecAddress = SpecAddress([5; 32]);

    fn guard(config: SpecAddress) -> Option<GuardTarget> {
        Some(GuardTarget { program: SpecAddress(crate::ID.to_bytes()), config })
    }

    #[test]
    fn a_narrow_only_scope_creates_the_config_only_before_it_names_the_guard() {
        assert!(may_create_config(ScopeLock::NarrowOnly, None, &CONFIG));
        assert!(may_create_config(ScopeLock::NarrowOnly, guard(SpecAddress([6; 32])), &CONFIG));
        assert!(!may_create_config(ScopeLock::NarrowOnly, guard(CONFIG), &CONFIG));
    }

    #[test]
    fn an_editable_scope_creates_the_config_and_a_frozen_scope_does_not() {
        assert!(may_create_config(ScopeLock::Editable, guard(CONFIG), &CONFIG));
        assert!(!may_create_config(ScopeLock::Frozen, None, &CONFIG));
    }
}
