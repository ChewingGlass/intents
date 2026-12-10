//! The builder of `chewing.glass/bpf.program.upgrade` (`instructions/build_upgrade_v1.rs`) and
//! `chewing.glass/pmp.program.setIdl` (`instructions/build_set_idl_v1.rs`).

use anchor_lang::prelude::*;

extern crate alloc;

mod instructions;
mod refusal;

pub use instructions::*;
pub use refusal::Refusal;

declare_id!("ProgsxUXqXPTULNTyRnRyNd9fiPGER3BsLjPH9MN1mc");

#[program]
pub mod program_builder {
    use super::*;

    pub fn build_upgrade_v1(ctx: &mut Context<BuildUpgradeV1>, bumps: &[u8]) -> Result<()> {
        instructions::build_upgrade_v1::handler(ctx, bumps)
    }

    pub fn build_set_idl_v1(ctx: &mut Context<BuildSetIdlV1>, bumps: &[u8]) -> Result<()> {
        instructions::build_set_idl_v1::handler(ctx, bumps)
    }
}
