//! A release: the upgrade of `build_upgrade_v1`, then the IDL set of `build_set_idl_v1`, in one
//! instruction list. The IDL set reads only the program data's authority, and the upgrade does not
//! change it, so both build against the same accounts. The outputs are the upgrade's, then the IDL
//! set's.

use anchor_lang::prelude::*;
use intents_builder::Build;

use crate::build_set_idl_v1::{set_idl, SetIdlAccounts};
use crate::build_upgrade_v1::{upgrade, UpgradeAccounts};
use crate::refusal::finish;

#[derive(Accounts)]
pub struct BuildReleaseV1 {
    pub authority: UncheckedAccount,
    pub program: UncheckedAccount,
    pub buffer: UncheckedAccount,
    pub spill: UncheckedAccount,
    pub program_data: UncheckedAccount,
    pub verify_record: UncheckedAccount,
    pub idl_buffer: UncheckedAccount,
    pub metadata: UncheckedAccount,
}

pub(crate) fn handler(ctx: &mut Context<BuildReleaseV1>, bumps: &[u8]) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildReleaseV1 as TryAccounts>::HEADER_SIZE, &remaining, bumps)?;
    let accounts = &ctx.accounts;
    let upgrade_accounts = UpgradeAccounts {
        authority: &accounts.authority,
        program: &accounts.program,
        buffer: &accounts.buffer,
        spill: &accounts.spill,
        program_data: &accounts.program_data,
        verify_record: &accounts.verify_record,
    };
    let set_idl_accounts = SetIdlAccounts {
        authority: &accounts.authority,
        program: &accounts.program,
        buffer: &accounts.idl_buffer,
        metadata: &accounts.metadata,
        program_data: &accounts.program_data,
    };

    let built = upgrade(&mut build, &upgrade_accounts).and_then(|()| set_idl(&mut build, &set_idl_accounts));

    finish(built, build)
}
