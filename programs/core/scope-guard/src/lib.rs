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
use state::{ConfigV1, CONFIG_LEN};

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

/// Each instruction other than the hooks, by Anchor's discriminators. The entrypoint sends the
/// hooks to [`route_hook`], because their claim is not borsh.
#[program]
pub mod scope_guard {
    use super::*;

    pub fn configure(ctx: &mut Context<Configure>, config: [u8; CONFIG_LEN]) -> Result<()> {
        instructions::configure(ctx, ConfigV1::parse(&config)?)
    }

    pub fn register(ctx: &mut Context<Register>) -> Result<()> {
        instructions::register(ctx)
    }

    pub fn schedule(ctx: &mut Context<Schedule>, args: ScheduleArgs) -> Result<()> {
        instructions::schedule(ctx, args)
    }

    pub fn cancel(ctx: &mut Context<Cancel>, digest: [u8; 32]) -> Result<()> {
        instructions::cancel(ctx, digest)
    }
}

/// Sends a hook to its handler by the discriminator at the start of its data.
pub fn route_hook(program_id: &Address, cursor: &mut AccountCursor, data: &[u8], accounts: usize) -> Result<()> {
    require!(program_id == &ID, ProgramError::IncorrectProgramId);

    match data.first_chunk() {
        Some(&GUARD_BEFORE_V2) => run_handler::<GuardBefore, _>(program_id, cursor, data, accounts, |ctx, ()| {
            guard_before(ctx, &BeforeClaim::parse(data).map_err(|_| ProgramError::InvalidInstructionData)?)
        }),
        Some(&GUARD_AFTER_V2) => run_handler::<GuardAfter, _>(program_id, cursor, data, accounts, |ctx, ()| {
            guard_after(ctx, &AfterClaim::parse(data).map_err(|_| ProgramError::InvalidInstructionData)?)
        }),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}
