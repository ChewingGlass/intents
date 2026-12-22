//! The nested calls of a step: the stored `execute` that a multisig proposal makes, or each one that
//! a vote approves. The builder reads the same bytes as `{builder.nestedCall}`.
//!
//! allow-verbose: the planner writes these bytes, and the registry and a builder read them.
//! `data` is a `Vec<u8>` with the whole instruction data of the stored `execute`, the discriminator
//! included. `accounts` is a `u32` count, then an [`AccountMetaV1`] of 33 bytes per account. Only a
//! step that stores a new message states the accounts. A step holds its calls one after the other.

use alloc::vec::Vec;
use core::mem::size_of;

use super::cursor::ByteCursor;
use super::execute_args::{ExecuteArgsView, StepView};
use crate::builder::AccountMetaV1;
use crate::{SpecError, EXECUTE};

/// How many accounts each nested call adds to its step, after the step's own accounts and before its
/// builder's program data: the interface index, the implementation index, the interface version and
/// the implementation version of the nested step's intent.
pub const NESTED_DOCUMENT_ACCOUNTS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NestedCallView<'a> {
    pub data: &'a [u8],
    pub accounts: &'a [AccountMetaV1],
}

impl<'a> NestedCallView<'a> {
    /// The whole of `bytes` must be the call.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(bytes, SpecError::Truncated);
        let call = Self::read(&mut cursor)?;

        match cursor.rest().is_empty() {
            true => Ok(call),
            false => Err(SpecError::LengthMismatch),
        }
    }

    /// The nested calls of a step, which must be the whole of `bytes`. A step with none has no bytes.
    pub fn list(bytes: &'a [u8]) -> Result<Vec<Self>, SpecError> {
        let mut cursor = ByteCursor::new(bytes, SpecError::Truncated);

        core::iter::from_fn(|| (!cursor.rest().is_empty()).then(|| Self::read(&mut cursor))).collect()
    }

    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let data = cursor.u32_vec()?;
        let count = usize::try_from(cursor.u32()?).map_err(|_| SpecError::OutOfBounds)?;
        let len = count.checked_mul(size_of::<AccountMetaV1>()).ok_or(SpecError::OutOfBounds)?;
        let accounts = bytemuck::try_cast_slice(cursor.take(len)?).map_err(|_| SpecError::Truncated)?;

        Ok(Self { data, accounts })
    }

    #[cfg(not(target_os = "solana"))]
    pub fn bytes(&self) -> Result<Vec<u8>, SpecError> {
        let mut bytes = Vec::new();
        super::write_vec(&mut bytes, self.data)?;
        bytes.extend_from_slice(&super::count(self.accounts.len())?);
        bytes.extend_from_slice(bytemuck::cast_slice(self.accounts));

        Ok(bytes)
    }
}

/// The arguments of an `execute` that a program stores and calls later. It has one step, which has
/// no nested call. It declares no principal, no relay fee, no guard and no label, because a stored
/// call that declares one would not say so in the text that the members sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredExecute<'a> {
    step: StepView<'a>,
    expires_at: u64,
}

impl<'a> StoredExecute<'a> {
    /// The whole of `data` must be the instruction data of such a call.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let args = ExecuteArgsView::parse(data.strip_prefix(&EXECUTE).ok_or(SpecError::WrongKind)?)?;
        let [step] = args.steps[..] else { return Err(SpecError::BadRecipe) };
        let states_only_the_step = args.issued_at == 0
            && args.principal.is_none()
            && args.relay_fee.is_none()
            && args.guards.is_empty()
            && args.labels.is_none()
            && step.supplied.is_empty()
            && step.nested_calls.is_empty();

        match states_only_the_step {
            true => Ok(Self { step, expires_at: args.expires_at }),
            false => Err(SpecError::BadRecipe),
        }
    }

    pub fn step(&self) -> &StepView<'a> {
        &self.step
    }

    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }
}

#[cfg(test)]
#[path = "nested_call_tests.rs"]
mod tests;
