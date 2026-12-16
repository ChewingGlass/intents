use anchor_lang::prelude::*;

/// The cluster's Unix time in seconds.
pub fn now() -> Result<u64> {
    u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| ProgramError::InvalidAccountData)
}
