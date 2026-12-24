//! The scope guard: delay, cooldown and spending limits for registry scopes. The registry calls
//! `GuardBefore` and `GuardAfter` around the steps of each `execute` call of a scope that names this
//! program as a guard.
//! The guard limits only the value that it can measure. An account of a kind that it does not know
//! passes, and its value is not counted.

use anchor_lang::prelude::*;
use anchor_lang::AccountCursor;
use intents_spec::chain::cluster::Cluster;
use intents_spec::registry::guard_hook::{AfterClaim, BeforeClaim, GUARD_AFTER_V2, GUARD_BEFORE_V2};

mod breaker;
mod clock;
mod code;
pub mod entrypoint;
pub mod error;
mod holdings;
mod hook;
pub mod instructions;
pub mod state;

pub use breaker::interface_key;
pub use code::{CallPhase, CloseAuthority, MintMode, TokenKind};
pub use error::GuardError;
use instructions::*;
use state::ConfigV1;

extern crate alloc;

#[cfg(all(feature = "devnet", feature = "mainnet"))]
compile_error!("Select one cluster: `devnet` or `mainnet`.");
#[cfg(feature = "devnet")]
pub(crate) const CLUSTER: Cluster = Cluster::Devnet;
#[cfg(feature = "mainnet")]
pub(crate) const CLUSTER: Cluster = Cluster::Mainnet;
// A build without a cluster feature uses the mainnet Vector address. A deployed program must not use it.
#[cfg(not(any(feature = "devnet", feature = "mainnet")))]
pub(crate) const CLUSTER: Cluster = Cluster::Localnet;

// The address on every cluster, which `devnet/programs.json` names and ship checks.
declare_id!("3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm");

pub const CONFIGURE: &[u8; 8] = b"ScopeCfg";
pub const REGISTER: &[u8; 8] = b"ScopeReg";
pub const SCHEDULE: &[u8; 8] = b"ScopeSch";
pub const CANCEL: &[u8; 8] = b"ScopeCan";

/// Sends an instruction to its handler by the opcode at the start of its data.
pub fn route(program_id: &Address, cursor: &mut AccountCursor, data: &[u8], accounts: usize) -> Result<()> {
    require!(program_id == &ID, ProgramError::IncorrectProgramId);
    let (opcode, next) = data.split_first_chunk().ok_or(ProgramError::InvalidInstructionData)?;

    match (opcode, next) {
        (&GUARD_BEFORE_V2, _) => run_handler::<GuardBefore, _>(program_id, cursor, data, accounts, |ctx, ()| {
            guard_before(ctx, &BeforeClaim::parse(data).map_err(|_| ProgramError::InvalidInstructionData)?)
        }),
        (&GUARD_AFTER_V2, _) => run_handler::<GuardAfter, _>(program_id, cursor, data, accounts, |ctx, ()| {
            guard_after(ctx, &AfterClaim::parse(data).map_err(|_| ProgramError::InvalidInstructionData)?)
        }),
        (CONFIGURE, next) => run_handler::<Configure, _>(program_id, cursor, next, accounts, |ctx, ()| {
            configure(ctx, ConfigV1::parse(next)?)
        }),
        (REGISTER, []) => run_handler::<Register, _>(program_id, cursor, next, accounts, |ctx, ()| register(ctx)),
        (SCHEDULE, args) => run_handler::<Schedule, _>(program_id, cursor, args, accounts, |ctx, ()| {
            schedule(ctx, ScheduleArgs::parse(args)?)
        }),
        (CANCEL, digest) => run_handler::<Cancel, _>(program_id, cursor, digest, accounts, |ctx, ()| {
            cancel(ctx, <[u8; 32]>::try_from(digest).map_err(|_| ProgramError::InvalidInstructionData)?)
        }),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}
