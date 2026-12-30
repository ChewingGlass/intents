//! A release: the upgrade of `build_upgrade_v1`, then the IDL set of `build_set_idl_v1`, in one
//! instruction list. The IDL set reads only the program data's authority, and the upgrade does not
//! change it, so both build against the same accounts. The outputs are the upgrade's, then the IDL
//! set's.

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::Build;

use crate::build_set_idl_v1::{set_idl, MetadataState, PmpBuffer, SetIdlAccounts};
use crate::build_upgrade_v1::upgrade;
use crate::refusal::finish;

#[derive(Accounts)]
pub struct BuildReleaseV1 {
    pub upgrade: Nested<crate::build_upgrade_v1::BuildUpgradeV1>,
    pub idl_buffer: Loaded<PmpBuffer>,
    /// A program can have no IDL yet.
    pub metadata: Loaded<Option<MetadataState>>,
}

pub(crate) fn handler(ctx: &mut Context<BuildReleaseV1>, max_rent: Option<u64>, bumps: &[u8]) -> Result<()> {
    let mut build = Build::from_context(ctx, bumps)?;
    let accounts = &ctx.accounts;
    let set_idl_accounts = SetIdlAccounts {
        authority: &accounts.upgrade.authority,
        program: accounts.upgrade.program.address(),
        buffer: &accounts.idl_buffer,
        metadata: &accounts.metadata,
        program_data: &accounts.upgrade.program_data,
    };

    let built = upgrade(&mut build, &accounts.upgrade).and_then(|()| set_idl(&mut build, &set_idl_accounts, max_rent));

    finish(built, build)
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use crate::build_set_idl_v1::SetIdlOutputs;
    use crate::build_upgrade_v1::UpgradeOutputs;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(UpgradeOutputs::FIELDS.iter().chain(SetIdlOutputs::FIELDS), "solana.org/program.release");
    }
}
