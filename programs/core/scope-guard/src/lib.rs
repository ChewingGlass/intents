//! The scope guard: delay, cooldown and spending limits for registry scopes. The registry calls
//! `GuardBefore` and `GuardAfter` around the steps of each `execute` call of a scope that names this
//! program as a guard.
//! The guard limits only the value that it can measure. An account of a kind that it does not know
//! passes, and its value is not counted.

use anchor_lang::prelude::*;
use anchor_lang::AccountCursor;
use intents_spec::chain::cluster::Cluster;
use intents_spec::registry::guard_hook::{AfterClaim, BeforeClaim, GUARD_AFTER_V3, GUARD_BEFORE_V3};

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
pub use code::{CallPhase, CloseAuthority, MintMode, TokenKind, Unlisted};
pub use error::GuardError;
use instructions::*;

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

    /// Replaces the whole rule set.
    pub fn configure(ctx: &mut Context<Configure>, args: ConfigureArgs) -> Result<()> {
        let next = RuleSet::of(&args)?;

        write_rules(ctx, &next)
    }

    /// Sets the cap of one mint, and keeps the other rules.
    pub fn set_mint_rule(ctx: &mut Context<Configure>, rule: MintRuleArgs) -> Result<()> {
        let mut next = ctx.accounts.stored_rules()?;
        next.set_mint(&rule)?;

        write_rules(ctx, &next)
    }

    pub fn remove_mint_rule(ctx: &mut Context<Configure>, mint: Address) -> Result<()> {
        let mut next = ctx.accounts.stored_rules()?;
        next.remove_mint(&mint)?;

        write_rules(ctx, &next)
    }

    /// Sets the delay and the cooldown of one interface, and keeps the other rules.
    pub fn set_timing(ctx: &mut Context<Configure>, args: InterfaceTimingArgs) -> Result<()> {
        let mut next = ctx.accounts.stored_rules()?;
        next.set_timing(&args.rule()?);

        write_rules(ctx, &next)
    }

    pub fn remove_timing(ctx: &mut Context<Configure>, interface: InterfaceRef) -> Result<()> {
        let mut next = ctx.accounts.stored_rules()?;
        next.remove_timing(&interface.key())?;

        write_rules(ctx, &next)
    }

    /// Sets what a mint that no rule names may lose: nothing, or any amount.
    pub fn set_unlisted(ctx: &mut Context<Configure>, unlisted: u8) -> Result<()> {
        let mut next = ctx.accounts.stored_rules()?;
        next.unlisted = rules::unlisted(unlisted)?;

        write_rules(ctx, &next)
    }

    pub fn register(ctx: &mut Context<Register>) -> Result<()> {
        instructions::register(ctx)
    }

    /// Schedules the stated `action`: the version accounts of its documents, then its intent.
    pub fn schedule(ctx: &mut Context<Schedule>, action: Vec<u8>) -> Result<()> {
        instructions::schedule(ctx, action)
    }

    pub fn cancel(ctx: &mut Context<Cancel>, action: Vec<u8>) -> Result<()> {
        instructions::cancel(ctx, action)
    }

    pub fn cancel_by_version(ctx: &mut Context<Cancel>, args: CancelByVersionArgs) -> Result<()> {
        instructions::cancel_by_version(ctx, args)
    }

    pub fn release(ctx: &mut Context<Release>) -> Result<()> {
        instructions::release(ctx)
    }
}

/// Sends a hook to its handler by the discriminator at the start of its data.
pub fn route_hook(program_id: &Address, cursor: &mut AccountCursor, data: &[u8], accounts: usize) -> Result<()> {
    require!(program_id == &ID, ProgramError::IncorrectProgramId);

    match data.first_chunk() {
        Some(&GUARD_BEFORE_V3) => run_handler::<GuardBefore, _>(program_id, cursor, data, accounts, |ctx, ()| {
            guard_before(ctx, &BeforeClaim::parse(data).map_err(|_| ProgramError::InvalidInstructionData)?)
        }),
        Some(&GUARD_AFTER_V3) => run_handler::<GuardAfter, _>(program_id, cursor, data, accounts, |ctx, ()| {
            guard_after(ctx, &AfterClaim::parse(data).map_err(|_| ProgramError::InvalidInstructionData)?)
        }),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}
