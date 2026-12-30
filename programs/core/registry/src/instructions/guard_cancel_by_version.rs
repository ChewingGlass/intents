//! The registry cancels each schedule of an action of one pair of version accounts. The text names
//! the two accounts, so a cancel works when the registry can no longer read the action's documents.
//! Only `execute` signs as the guard's executor, for a step of `guard.cancelByVersion`
//! (`crate::verify::guard_calls`).

use anchor_lang::prelude::*;
use intents_spec::registry::guard_hook::GUARD_CANCEL_BY_VERSION;

use super::guard_cancel::GuardCancel;

/// The interface and the implementation version accounts of the cancelled actions.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct GuardCancelByVersionArgs {
    pub interface: Address,
    pub implementation: Address,
}

pub fn guard_cancel_by_version(ctx: &mut Context<GuardCancel>, args: GuardCancelByVersionArgs) -> Result<()> {
    let data = [GUARD_CANCEL_BY_VERSION.as_slice(), args.interface.as_ref(), args.implementation.as_ref()].concat();

    ctx.accounts.call(&data)
}
