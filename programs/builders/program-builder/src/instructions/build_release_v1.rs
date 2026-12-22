//! A release: the upgrade of `build_upgrade_v1`, then the IDL set of `build_set_idl_v1`, in one
//! instruction list. The IDL set reads only the program data's authority, and the upgrade does not
//! change it, so both build against the same accounts. The outputs are the upgrade's, then the IDL
//! set's.

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::Build;

use crate::build_set_idl_v1::{set_idl, MetadataState, SetIdlAccounts};
use crate::build_upgrade_v1::upgrade;
use crate::refusal::finish;

#[derive(Accounts)]
pub struct BuildReleaseV1 {
    pub upgrade: Nested<crate::build_upgrade_v1::BuildUpgradeV1>,
    pub idl_buffer: Loaded<MetadataState>,
    /// A program can have no IDL yet.
    pub metadata: Loaded<Option<MetadataState>>,
}

pub(crate) fn handler(ctx: &mut Context<BuildReleaseV1>, bumps: &[u8]) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildReleaseV1 as TryAccounts>::HEADER_SIZE, remaining, bumps)?;
    let accounts = &ctx.accounts;
    let set_idl_accounts = SetIdlAccounts {
        authority: &accounts.upgrade.authority,
        program: accounts.upgrade.program.address(),
        buffer: &accounts.idl_buffer,
        metadata: &accounts.metadata,
        program_data: &accounts.upgrade.program_data,
    };

    let built = upgrade(&mut build, &accounts.upgrade).and_then(|()| set_idl(&mut build, &set_idl_accounts));

    finish(built, build)
}
