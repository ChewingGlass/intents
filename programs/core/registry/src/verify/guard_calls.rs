//! The registry's calls of a guard for a step that schedules or cancels an action: `guard_schedule`,
//! `guard_cancel` and `guard_cancel_by_version`. Each needs the signature of the guard's executor
//! PDA, and passes it to the guard, which accepts a schedule or a cancel only with it. Only `execute`
//! signs as the executor for such a call, after [`check`], so no other caller reaches the guard.
//!
//! A step holds at most one guard call, and only a step of the solana.org interface of that call.
//! The action of a schedule or a cancel is the step's stated action, which its text renders. So no
//! step adds or removes an entry that its text does not show.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::ProgramHasher;
use intents_engine::Recipe;
use intents_spec::registry::guard::{
    CANCEL_BY_VERSION_INTERFACE_KEY, CANCEL_SCHEDULE_INTERFACE_KEY, SCHEDULE_V2_INTERFACE_KEY,
};
use intents_spec::registry::guard_hook::{executor_seeds, EXECUTOR_SEED};
use intents_spec::registry::scope_rule;
use intents_spec::{AccountRole, Versioned};
use pinocchio::cpi::{invoke_signed_with_slice, invoke_with_slice, Seed, Signer as Seeds};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::RegistryError;
use crate::instruction::{GuardCancel, GuardCancelByVersion, GuardSchedule};
use crate::state::spec_address;
use crate::verify::refused;
use crate::verify::span::SpanInstruction;

/// A guard program and its executor PDA, which signs the registry instruction that calls the guard.
pub struct GuardExecutor<'a> {
    pub guard: &'a AccountView,
    pub executor: &'a AccountView,
}

impl GuardExecutor<'_> {
    /// Calls the guard with `data`: the executor as a signer, then `accounts` in their roles. The
    /// registry writes `data` itself, so no caller can make the executor sign a hook.
    pub fn call(&self, accounts: &[(&AccountView, AccountRole)], data: &[u8]) -> Result<()> {
        let views: Vec<&AccountView> =
            core::iter::once(self.executor).chain(accounts.iter().map(|(view, _)| *view)).collect();
        let roles = core::iter::once(AccountRole::ReadonlySigner).chain(accounts.iter().map(|(_, role)| *role));
        let metas: Vec<InstructionAccount<'_>> = views
            .iter()
            .zip(roles)
            .map(|(view, role)| InstructionAccount::new(view.address(), role.writable(), role.signer()))
            .collect();
        let instruction = InstructionView { program_id: self.guard.address(), data, accounts: &metas };

        invoke_with_slice(&instruction, &views)
    }
}

/// The executor PDA that `execute` signs a step's guard call with. The call names the guard first.
pub struct CallExecutor {
    pub address: Address,
    guard: Address,
    bump: u8,
}

impl CallExecutor {
    /// The executor of `instruction`, or `None` when it is no guard call.
    pub fn of(instruction: &SpanInstruction<'_>) -> Result<Option<Self>> {
        if StepGuardCall::of(instruction).is_none() {
            return Ok(None);
        }

        let guard = *instruction.accounts.first().ok_or(RegistryError::GuardCallDiffers)?.key.address();
        let program = spec_address(&guard);
        let seeds = executor_seeds(&program);
        let found = intents_engine::find_program_address_and_bump(&seeds, &spec_address(&crate::ID));
        let found = found.ok_or(RegistryError::GuardCallDiffers)?;

        Ok(Some(Self { address: Address::new_from_array(found.address.0), guard, bump: found.bump }))
    }

    pub fn invoke(&self, instruction: &InstructionView<'_, '_, '_, '_>, views: &[&AccountView]) -> Result<()> {
        let bump = [self.bump];
        let seeds = [Seed::from(EXECUTOR_SEED), Seed::from(self.guard.as_ref()), Seed::from(&bump)];

        invoke_signed_with_slice(instruction, views, &[Seeds::from(&seeds)])
    }
}

/// The data of a guard call: its discriminator, then `action` as a Borsh `Vec<u8>`.
pub fn action_data(discriminator: &[u8; 8], action: &[u8]) -> Result<Vec<u8>> {
    let len = u32::try_from(action.len()).map_err(|_| RegistryError::GuardCallDiffers)?;

    Ok([discriminator.as_slice(), &len.to_le_bytes(), action].concat())
}

/// A registry instruction of a step's build that calls a guard, with its arguments.
enum StepGuardCall<'d> {
    Schedule(&'d [u8]),
    Cancel(&'d [u8]),
    CancelByVersion,
}

impl<'d> StepGuardCall<'d> {
    fn of(instruction: &'d SpanInstruction<'_>) -> Option<Self> {
        if *instruction.program.address() != crate::ID {
            return None;
        }

        let (discriminator, args) = instruction.data.split_first_chunk::<8>()?;
        match discriminator.as_slice() {
            data if data == GuardSchedule::DISCRIMINATOR => Some(Self::Schedule(args)),
            data if data == GuardCancel::DISCRIMINATOR => Some(Self::Cancel(args)),
            data if data == GuardCancelByVersion::DISCRIMINATOR => Some(Self::CancelByVersion),
            _ => None,
        }
    }
}

/// Whether `instruction` is a registry instruction that calls a guard. Its accounts name the
/// guard's executor.
pub fn is_guard_call(instruction: &SpanInstruction<'_>) -> bool {
    StepGuardCall::of(instruction).is_some()
}

/// Fails unless the step's build holds the one guard call of its interface, with the step's stated
/// action as the action of a schedule or a cancel. A step of another interface holds no guard call.
pub fn check(built: &[SpanInstruction<'_>], recipe: &Recipe<'_>) -> Result<()> {
    let mut calls = built.iter().filter_map(StepGuardCall::of);
    let call = calls.next();
    require!(calls.next().is_none(), RegistryError::GuardCallDiffers);

    let key = interface_key(recipe);
    let stated = recipe.stated_intent().map_err(refused)?;
    let allowed = match call {
        Some(StepGuardCall::Schedule(args)) => key == SCHEDULE_V2_INTERFACE_KEY && states(stated, args),
        Some(StepGuardCall::Cancel(args)) => key == CANCEL_SCHEDULE_INTERFACE_KEY && states(stated, args),
        Some(StepGuardCall::CancelByVersion) => key == CANCEL_BY_VERSION_INTERFACE_KEY,
        None => !GUARD_CALL_INTERFACE_KEYS.contains(&key),
    };
    require!(allowed, RegistryError::GuardCallDiffers);

    Ok(())
}

/// The interfaces whose step must hold its guard call. Without the call, the text of such a step
/// would state a schedule or a cancel that does not happen.
const GUARD_CALL_INTERFACE_KEYS: [[u8; 32]; 3] =
    [SCHEDULE_V2_INTERFACE_KEY, CANCEL_SCHEDULE_INTERFACE_KEY, CANCEL_BY_VERSION_INTERFACE_KEY];

/// The scope key of the step's interface at its major, which names what the step does.
pub fn interface_key(recipe: &Recipe<'_>) -> [u8; 32] {
    let id = recipe.interface().id();

    scope_rule::interface_key::<ProgramHasher>(&id.publisher, &id.name_hash, id.version.major.get())
}

/// Whether `args` is exactly the Borsh `Vec<u8>` of the stated action: its version accounts, then
/// its intent.
fn states(stated: Option<Versioned<'_>>, args: &[u8]) -> bool {
    let Some(stated) = stated else { return false };
    let Some((len, action)) = args.split_first_chunk::<4>() else { return false };
    let Some((versions, intent)) = action.split_first_chunk::<64>() else { return false };
    let whole = usize::try_from(u32::from_le_bytes(*len)).is_ok_and(|len| len == action.len());

    whole && versions == bytemuck::bytes_of(&stated.versions) && intent == stated.bytes
}
