use anchor_lang::prelude::*;
use intents_spec::registry::guard::schedule::remove_versions;
use intents_spec::{Address as SpecAddress, IntentVersions};

use super::cancel::Cancel;
use crate::error::GuardError;
use crate::state::counter_tail;

/// The version accounts of the actions that a cancel by version removes.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone, Copy)]
pub struct CancelByVersionArgs {
    pub interface: Address,
    pub implementation: Address,
}

/// Removes each schedule of an action of the two version accounts. The text of this cancel names the
/// accounts, so it stays true when the registry can no longer read the documents of the action.
pub fn cancel_by_version(ctx: &mut Context<Cancel>, args: CancelByVersionArgs) -> Result<()> {
    let versions = IntentVersions {
        interface: SpecAddress(args.interface.to_bytes()),
        implementation: SpecAddress(args.implementation.to_bytes()),
    };
    let schedules = counter_tail(&mut ctx.accounts.counter)?.schedules;
    let freed = remove_versions(schedules, &versions).map_err(|_| GuardError::WrongVersion)?;
    require!(freed > 0, GuardError::NotScheduled);

    ctx.accounts.free(freed)
}
