//! The programs and sysvars that the planner names by address.

pub use intents_engine::payers::SYSTEM_PROGRAM;
pub use intents_engine::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};
pub use intents_engine::ASSOCIATED_TOKEN_PROGRAM;
use intents_spec::Address;

use crate::PlanError;

pub const CLOCK_SYSVAR: Address = named("SysvarC1ock11111111111111111111111111111111");
/// The owner of every sysvar account.
pub const SYSVAR_OWNER: Address = named("Sysvar1111111111111111111111111111111111111");

/// The offset of `unix_timestamp` in the Clock sysvar's data, after the slot, the epoch start
/// timestamp, the epoch, and the leader schedule epoch.
const CLOCK_UNIX_TIMESTAMP: usize = 32;

const fn named(base58: &str) -> Address {
    Address(solana_address::Address::from_str_const(base58).to_bytes())
}

/// The Clock sysvar's `slot`, its first field.
pub fn clock_slot(data: &[u8]) -> Result<u64, PlanError> {
    data.first_chunk::<8>().map(|slot| u64::from_le_bytes(*slot)).ok_or(PlanError::BadClock)
}

/// The Clock sysvar's `unix_timestamp`.
pub fn clock_unix_seconds(data: &[u8]) -> Result<u64, PlanError> {
    let timestamp = data.get(CLOCK_UNIX_TIMESTAMP..).and_then(<[u8]>::first_chunk::<8>).ok_or(PlanError::BadClock)?;

    u64::try_from(i64::from_le_bytes(*timestamp)).map_err(|_| PlanError::BadClock)
}
