//! The Vector verifier of Ed25519 owners: a Vector account whose owner signs the text of an intent
//! with an Ed25519 key. `packages/intents/DESIGN.md`, section 4.7, gives the design.
//! `intents-vector-text` parses the requests and builds the text. This program reads the accounts,
//! calls the registry, holds the pause and checks the signature.

use anchor_lang::prelude::*;
use intents_vector_text::{Cluster, Deployment};

mod cancel;
mod entrypoint;
pub mod error;
mod flow;
pub mod instructions;
mod intent;
mod owner;
mod scheme;
mod scope;
mod span;
pub mod state;

extern crate alloc;

pub use instructions::*;

declare_id!("3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM");

#[cfg(all(feature = "devnet", feature = "mainnet"))]
compile_error!("Select one cluster: `devnet` or `mainnet`.");
#[cfg(feature = "devnet")]
pub const CLUSTER: Cluster = Cluster::Devnet;
#[cfg(feature = "mainnet")]
pub const CLUSTER: Cluster = Cluster::Mainnet;
// A build without a cluster feature signs `Network: localnet`. A deployed program must not use it.
#[cfg(not(any(feature = "devnet", feature = "mainnet")))]
pub const CLUSTER: Cluster = Cluster::Localnet;

pub const VECTOR_PROGRAM: Address = Address::new_from_array(CLUSTER.vector().0);

fn deployment() -> Deployment<'static> {
    Deployment { verifier: &crate::ID, vector: &VECTOR_PROGRAM, cluster: CLUSTER }
}

/// Each discriminator is one byte. Vector calls `Verify` with the tag 0 and `Expand` with no data,
/// which `entrypoint.rs` takes before this dispatch.
#[program]
pub mod text_ed25519 {
    use super::*;

    #[discrim = 0]
    #[access_control(instructions::require_top_level())]
    pub fn verify(ctx: &mut Context<Verify>) -> Result<()> {
        instructions::verify(ctx)
    }

    #[discrim = 0x88]
    #[access_control(instructions::require_top_level())]
    pub fn begin_flow_step(ctx: &mut Context<BeginFlowStep>) -> Result<()> {
        instructions::begin_flow_step(ctx)
    }

    #[discrim = 0x80]
    #[access_control(args.check())]
    pub fn initialize_pause(ctx: &mut Context<InitializePause>, args: InitializePauseArgs) -> Result<()> {
        instructions::initialize_pause(ctx, args)
    }

    #[discrim = 0x81]
    pub fn pause(ctx: &mut Context<SetPaused>) -> Result<()> {
        instructions::set_paused(ctx, true)
    }

    #[discrim = 0x82]
    pub fn unpause(ctx: &mut Context<SetPaused>) -> Result<()> {
        instructions::set_paused(ctx, false)
    }

    #[discrim = 0x83]
    #[access_control(state::require_key(&authority))]
    pub fn set_pause_authority(ctx: &mut Context<SetPauseAuthority>, authority: Address) -> Result<()> {
        instructions::set_pause_authority(ctx, authority)
    }

    #[discrim = 0x84]
    #[access_control(state::require_key(&admin))]
    pub fn set_pause_admin(ctx: &mut Context<SetPauseAdmin>, admin: Address) -> Result<()> {
        instructions::set_pause_admin(ctx, admin)
    }
}

#[cfg(test)]
mod tests;
