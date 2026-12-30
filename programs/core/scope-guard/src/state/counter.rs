//! What the instructions read and change in a counter: its scope, wallet and phase, and the length
//! and rent of its scheduled actions.

use anchor_lang::prelude::*;
use anchor_lang::AccountRealloc;
use intents_spec::registry::guard::CallPhase;

use super::{counter_state, Counter};
use crate::error::GuardError;

/// The fields of a counter that an accounts struct checks.
pub struct CounterIdentity {
    pub scope: Address,
    pub wallet: Address,
    pub phase: core::result::Result<CallPhase, intents_spec::SpecError>,
}

/// The scope, the wallet and the phase of `counter`. A counter that does not read has none.
pub fn counter_identity(counter: &Counter) -> Result<CounterIdentity> {
    let state = counter_state(counter)?;
    let fixed = state.fixed_part();

    Ok(CounterIdentity {
        scope: Address::new_from_array(fixed.scope.0),
        wallet: Address::new_from_array(fixed.wallet.0),
        phase: fixed.phase.get(),
    })
}

/// Takes the last `freed` bytes off the counter. Their rent stays in the counter as spare, which the
/// next schedule spends first. The hooks cannot write the wallet, so a run cannot pay it back.
pub fn shrink_keeping_rent(counter: &mut Counter, freed: usize) -> Result<()> {
    let len = counter.len().checked_sub(freed).ok_or(GuardError::WrongVersion)?;
    let space = Counter::try_space_for(u32::try_from(len).map_err(|_| ProgramError::ArithmeticOverflow)?)?;
    let itself = *counter.account();
    counter.truncate(len);

    counter.realloc_account(space, itself, false)
}

/// Moves the lamports of `counter` above its rent minimum to `wallet`.
pub fn release_spare(counter: &Counter, wallet: &AccountView) -> Result<()> {
    let mut from = *counter.account();
    let mut to = *wallet;
    let minimum = Rent::get()?.try_minimum_balance(from.data_len())?;
    // allow-account-check: the spare rent is the balance above the rent minimum
    let held = from.lamports();
    // allow-account-check: the credit adds to the wallet's balance
    let credited = to.lamports().checked_add(held.saturating_sub(minimum)).ok_or(ProgramError::ArithmeticOverflow)?;

    from.set_lamports(held.min(minimum));
    to.set_lamports(credited);

    Ok(())
}
