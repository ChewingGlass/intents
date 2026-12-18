//! A loosening of an editable scope: wider entries, a longer maximum message age, a guard that is
//! removed, a change of the followed scope, a shorter loosening delay, or a new authority. While the scope's delay is nonzero, the first
//! run of a loosening records it as pending, and only a second run of the same change between one
//! and two delays later applies it. The scope authority cancels a pending change. A tightening applies at once.
//! Each loosening checks its inputs before the gate, so an invalid change never waits as pending.
//! The pending account exists while the scope has a delay, so a loosening moves no lamports. A
//! definition that loosens a scope then needs no rent allowance.

use anchor_lang::prelude::*;
use bytemuck::cast_slice;
use intents_spec::registry::scope::{ScopeEntry, ScopeLock};
use intents_spec::wire::PodU16;

use crate::error::RegistryError;
use crate::instructions::change_scope::ScopeEdit;
use crate::state::scope::ScopeAccount;
use crate::state::scope_change::{Readiness, ScopeChangeV1, SCOPE_CHANGE_SEED};
use crate::state::{close, owned_fixed_mut, write_fixed};

const SECONDS_PER_HOUR: u64 = 3_600;
const SCOPE_CHANGE_LEN: usize = 8 + core::mem::size_of::<ScopeChangeV1>();

#[derive(Accounts)]
pub struct LoosenScope {
    #[account(mut)]
    pub scope: ScopeAccount,
    #[account(mut, address = scope.authority()? @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    pub system_program: Program<System>,
    /// Exists while the scope has a delay.
    #[account(mut, seeds = [SCOPE_CHANGE_SEED, scope.address().as_ref()], bump)]
    pub pending: UncheckedAccount,
}

#[derive(Accounts)]
pub struct CancelScopeChange {
    pub scope: ScopeAccount,
    #[account(address = scope.authority()? @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(mut, seeds = [SCOPE_CHANGE_SEED, scope.address().as_ref()], bump)]
    pub pending: Account<ScopeChangeV1>,
}

/// A change that loosens a scope. Its digest names it in the pending account.
pub enum Loosening<'a> {
    Widen(&'a [ScopeEntry]),
    MaximumAge(u32),
    RemoveGuard(&'a Address),
    Follows(Option<&'a Address>),
    Delay(u16),
    Authority(&'a Address),
}

impl Loosening<'_> {
    fn digest(&self) -> [u8; 32] {
        let zero = [0; 32];
        let bytes = match self {
            Self::Widen(entries) => [&[1][..], cast_slice(entries)].concat(),
            Self::MaximumAge(seconds) => [&[2][..], &seconds.to_le_bytes()].concat(),
            Self::RemoveGuard(program) => [&[3][..], program.as_ref()].concat(),
            Self::Follows(Some(scope)) => [&[6][..], scope.as_ref()].concat(),
            Self::Follows(None) => [&[6][..], &zero].concat(),
            Self::Delay(hours) => [&[4][..], &hours.to_le_bytes()].concat(),
            Self::Authority(authority) => [&[5][..], authority.as_ref()].concat(),
        };

        anchor_lang::sha256(&bytes)
    }
}

/// Whether a change applies in this run, or waits for the delay.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Apply,
    /// Applies the pending change, which `LoosenScope::finish` then clears.
    ApplyPending,
    Wait,
}

impl LoosenScope {
    /// The gate of `change` under a delay of `delay_hours`. A run of the pending change while it is
    /// ready applies it. A run before then refuses. Any other run records the change as pending, in
    /// place of the one that waited.
    pub fn gate(&mut self, delay_hours: u16, change: &Loosening<'_>, bump: u8) -> Result<Gate> {
        if delay_hours == 0 {
            return Ok(Gate::Apply);
        }

        let digest = change.digest();
        let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| RegistryError::InvalidScope)?;
        let delay = u64::from(delay_hours).checked_mul(SECONDS_PER_HOUR).ok_or(ProgramError::ArithmeticOverflow)?;
        self.open_pending(bump)?;
        let mut pending = *self.pending.account();
        let mut stored = owned_fixed_mut::<ScopeChangeV1>(&mut pending, ScopeChangeV1::DISCRIMINATOR)?;
        if stored.is_valid() && stored.digest == digest {
            match stored.readiness(now, delay)? {
                Readiness::Waiting => return Err(RegistryError::ScopeChangeNotReady.into()),
                Readiness::Ready => return Ok(Gate::ApplyPending),
                Readiness::Expired => (),
            }
        }

        *stored = ScopeChangeV1::new(digest, now);

        Ok(Gate::Wait)
    }

    /// Creates the pending account, with no change, when it is missing. The authority pays its rent
    /// once, when it sets a delay, so a later loosening moves no lamports.
    fn open_pending(&mut self, bump: u8) -> Result<()> {
        let mut pending = *self.pending.account();
        if pending.owned_by(&crate::ID) {
            return Ok(());
        }

        let seeds = [SCOPE_CHANGE_SEED, self.scope.address().as_ref(), &[bump]];
        anchor_lang::create_account_signed(self.authority.account(), &pending, SCOPE_CHANGE_LEN, &crate::ID, &seeds)?;
        let mut data = pending.try_borrow_mut()?;

        write_fixed(&mut data, ScopeChangeV1::DISCRIMINATOR, &ScopeChangeV1::none())
    }

    /// Clears the pending change after it applied.
    pub fn finish(&mut self, gate: Gate) -> Result<()> {
        if gate != Gate::ApplyPending {
            return Ok(());
        }

        let mut pending = *self.pending.account();
        *owned_fixed_mut::<ScopeChangeV1>(&mut pending, ScopeChangeV1::DISCRIMINATOR)? = ScopeChangeV1::none();

        Ok(())
    }

    /// Closes the pending account when the scope has no delay left. The authority takes its rent. It
    /// runs after the scope's resize, because a CPI refuses lamports that moved to its accounts from an
    /// account outside it.
    fn close_pending(&mut self) -> Result<()> {
        let mut pending = *self.pending.account();
        if !pending.owned_by(&crate::ID) {
            return Ok(());
        }

        let mut authority = *self.authority.account();

        close(&mut pending, &mut authority)
    }
}

/// A longer delay applies at once. A shorter one is a loosening of an editable scope. A delay above
/// zero creates the pending account, and a delay of zero closes it.
pub fn scope_set_loosen_delay(ctx: &mut Context<LoosenScope>, hours: u16) -> Result<()> {
    let mut edit = ScopeEdit::load(&ctx.accounts.scope)?;
    let current = edit.header.loosen_delay_hours.get();
    let shortens = hours < current;
    match edit.lock()? {
        ScopeLock::Editable => (),
        ScopeLock::NarrowOnly => require!(!shortens, RegistryError::ScopeLocked),
        ScopeLock::Frozen => return Err(RegistryError::ScopeLocked.into()),
    }

    let gate = match shortens {
        true => ctx.accounts.gate(current, &Loosening::Delay(hours), ctx.bumps.pending)?,
        false => Gate::Apply,
    };
    if gate == Gate::Wait {
        return Ok(());
    }

    edit.header.loosen_delay_hours = PodU16::new(hours);
    edit.save(&ctx.accounts.scope, &ctx.accounts.authority)?;
    ctx.accounts.finish(gate)?;

    match hours {
        0 => ctx.accounts.close_pending(),
        _ => ctx.accounts.open_pending(ctx.bumps.pending),
    }
}

/// Clears the pending change. The account stays for the next loosening.
pub fn scope_cancel_change(ctx: &mut Context<CancelScopeChange>) -> Result<()> {
    *ctx.accounts.pending = ScopeChangeV1::none();

    Ok(())
}
