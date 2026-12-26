use anchor_lang::prelude::*;

/// The cluster's Unix time in seconds and its slot, from one read of the clock.
pub struct Now {
    pub unix_seconds: u64,
    pub slot: u64,
}

impl Now {
    pub fn read() -> Result<Self> {
        let clock = Clock::get()?;
        let unix_seconds = u64::try_from(clock.unix_timestamp).map_err(|_| ProgramError::InvalidAccountData)?;

        Ok(Self { unix_seconds, slot: clock.slot })
    }
}
