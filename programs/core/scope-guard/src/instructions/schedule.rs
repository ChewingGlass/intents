use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;

use crate::clock::Now;
use crate::error::GuardError;
use crate::state::{counter_identity, counter_state_mut, Counter, MAX_SCHEDULE_WINDOW_SECONDS};

/// The wallet schedules an intent digest. The delay of an interface counts from this time.
#[derive(Accounts)]
pub struct Schedule {
    #[account(address = counter_identity(&counter)?.wallet @ GuardError::WrongWallet)]
    pub wallet: Signer,
    #[account(address = counter_identity(&counter)?.scope @ GuardError::WrongScope)]
    pub scope: AddressOnly,
    #[account(mut)]
    pub counter: Counter,
}

/// A request without a window gets the longest one.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScheduleArgs {
    pub digest: [u8; 32],
    pub window_seconds: Option<u32>,
}

impl ScheduleArgs {
    fn window_seconds(&self) -> u32 {
        self.window_seconds.unwrap_or(MAX_SCHEDULE_WINDOW_SECONDS)
    }

    pub fn check(&self) -> Result<()> {
        require!(self.digest != [0; 32], GuardError::BadSchedule);
        require!((1..=MAX_SCHEDULE_WINDOW_SECONDS).contains(&self.window_seconds()), GuardError::BadSchedule);

        Ok(())
    }
}

#[access_control(args.check())]
pub fn schedule(ctx: &mut Context<Schedule>, args: ScheduleArgs) -> Result<()> {
    let now = Now::read()?.unix_seconds;
    let mut state = counter_state_mut(&mut ctx.accounts.counter)?;
    let mut parts = state.parts().map_err(|_| GuardError::WrongVersion)?;

    crate::state::schedule(&mut parts, args.digest, now, args.window_seconds())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schedule_without_a_window_gets_the_longest_and_a_zero_window_is_refused() {
        let args = |window_seconds| ScheduleArgs { digest: [1; 32], window_seconds };

        assert_eq!(args(None).window_seconds(), MAX_SCHEDULE_WINDOW_SECONDS);
        assert!(args(None).check().is_ok());
        assert!(args(Some(0)).check().is_err());
        assert!(args(Some(MAX_SCHEDULE_WINDOW_SECONDS + 1)).check().is_err());
        assert!(ScheduleArgs { digest: [0; 32], window_seconds: None }.check().is_err());
    }
}
