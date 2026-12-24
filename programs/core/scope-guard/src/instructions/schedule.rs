use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;

use crate::clock::now;
use crate::error::GuardError;
use crate::state::{Counter, MAX_SCHEDULE_WINDOW_SECONDS};

/// The wallet schedules an intent digest. The delay of an interface counts from this time.
#[derive(Accounts)]
pub struct Schedule {
    #[account(address = counter.wallet_address() @ GuardError::WrongWallet)]
    pub wallet: Signer,
    #[account(address = counter.scope_address() @ GuardError::WrongScope)]
    pub scope: AddressOnly,
    #[account(mut)]
    pub counter: Counter,
}

pub struct ScheduleArgs {
    pub digest: [u8; 32],
    pub window_seconds: u32,
}

impl ScheduleArgs {
    /// The digest, then an optional window. A request without a window gets the longest one.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let (digest, rest) = data.split_first_chunk().ok_or(ProgramError::InvalidInstructionData)?;
        let window_seconds = match rest {
            [] => MAX_SCHEDULE_WINDOW_SECONDS,
            window => {
                u32::from_le_bytes(<[u8; 4]>::try_from(window).map_err(|_| ProgramError::InvalidInstructionData)?)
            }
        };

        Ok(Self { digest: *digest, window_seconds })
    }

    pub fn check(&self) -> Result<()> {
        require!(self.digest != [0; 32], GuardError::BadSchedule);
        require!((1..=MAX_SCHEDULE_WINDOW_SECONDS).contains(&self.window_seconds), GuardError::BadSchedule);

        Ok(())
    }
}

#[access_control(args.check())]
pub fn schedule(ctx: &mut Context<Schedule>, args: ScheduleArgs) -> Result<()> {
    ctx.accounts.counter.schedule(args.digest, now()?, args.window_seconds)
}
