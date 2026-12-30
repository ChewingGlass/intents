//! The nested calls of a step: the stored `execute` that a multisig proposal makes, or each one that
//! a vote approves. The builder reads the same bytes as `{builder.nestedCall}`.
//!
//! allow-verbose: the planner writes these bytes, and the registry and a builder read them.
//! `data` is a `Vec<u8>` with the whole instruction data of the stored `execute`, the discriminator
//! included. `accounts` is a `u32` count, then an [`AccountMetaV1`] of 33 bytes per account. Only a
//! step that stores a new message states the accounts. A step holds its calls one after the other.

#[cfg(not(target_os = "solana"))]
use alloc::vec::Vec;

use super::cursor::ByteCursor;
#[cfg(not(target_os = "solana"))]
use super::execute_args::ExecuteArgsView;
use super::execute_args::{counted_slice, AccountCount, ExecuteArgsInPlace, StepView, EXECUTE_FIXED_ACCOUNTS};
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

        cursor.finish()?;

        Ok(call)
    }

    /// The nested calls of a step, which must be the whole of `bytes`. A step with none has no bytes.
    #[cfg(not(target_os = "solana"))]
    pub fn list(bytes: &'a [u8]) -> Result<Vec<Self>, SpecError> {
        NestedCalls::parse(bytes)?.collect()
    }

    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let data = cursor.u32_vec()?;

        Ok(Self { data, accounts: counted_slice(cursor)? })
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

/// The nested calls of a step, read in place. `parse` reads each call once, so a later read of a
/// call fails only on bytes that changed.
#[derive(Clone, Copy)]
pub struct NestedCalls<'a> {
    cursor: ByteCursor<'a, SpecError>,
    remaining: usize,
}

impl<'a> NestedCalls<'a> {
    /// The calls must be the whole of `bytes`. A step with none has no bytes.
    #[inline]
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let cursor = ByteCursor::new(bytes, SpecError::Truncated);
        let mut walk = cursor;
        let remaining = core::iter::from_fn(|| (!walk.rest().is_empty()).then(|| NestedCallView::read(&mut walk)))
            .try_fold(0, |count: usize, call| call.map(|_| count.saturating_add(1)))?;

        Ok(Self { cursor, remaining })
    }

    pub fn len(&self) -> usize {
        self.remaining
    }

    pub fn is_empty(&self) -> bool {
        self.remaining == 0
    }
}

impl<'a> Iterator for NestedCalls<'a> {
    type Item = Result<NestedCallView<'a>, SpecError>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.remaining = self.remaining.checked_sub(1)?;
        let call = NestedCallView::read(&mut self.cursor);

        if call.is_err() {
            self.remaining = 0;
        }

        Some(call)
    }
}

/// The arguments of an `execute` that a program stores and calls later. It has one step, which has
/// no nested call and no chained input. It declares no principal, no relay fee, no guard and no label,
/// because a stored call that declares one would not say so in the text that the members sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredExecute<'a> {
    step: StepView<'a>,
    expires_at: u64,
}

impl<'a> StoredExecute<'a> {
    /// The whole of `data` must be the instruction data of such a call.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let args = ExecuteArgsInPlace::parse(data.strip_prefix(&EXECUTE).ok_or(SpecError::WrongKind)?)?;
        let mut steps = args.steps;
        let (Some(step), None) = (steps.next(), steps.next()) else { return Err(SpecError::BadRecipe) };
        let step = step?;
        let states_only_the_step = args.issued_at == 0
            && args.principal.is_none()
            && args.relay_fee.is_none()
            && args.guards.is_empty()
            && args.labels.is_none()
            && step.supplied.is_empty()
            && step.nested_calls.is_empty()
            && step.chained.is_none();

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

    /// Whether the call holds its intent and nothing else, as [`Self::of_intent`] writes it.
    pub fn states_only_its_intent(&self) -> bool {
        *self == Self { step: StepView { intent: self.step.intent, ..BARE_STEP }, expires_at: 0 }
    }

    /// The indexes in the instruction's accounts of the step's interface version and implementation
    /// version. A step's accounts start with the two indexes, then the two versions.
    pub fn version_indexes(&self) -> Option<[usize; 2]> {
        let [_, _, interface, implementation] = *self.step.accounts.first_chunk::<4>()?;
        let index = |position: u8| EXECUTE_FIXED_ACCOUNTS.checked_add(usize::from(position));

        Some([index(interface)?, index(implementation)?])
    }
}

const BARE_STEP: StepView<'static> = StepView {
    intent: &[],
    outputs: &[],
    builder_stated: &[],
    rent_cap: 0,
    accounts: &[],
    chain_len: AccountCount::new(0),
    supplied: &[],
    nested_calls: &[],
    builder_program_data: AccountCount::new(0),
    chained: None,
};

#[cfg(not(target_os = "solana"))]
impl StoredExecute<'_> {
    /// The data of a stored `execute` that holds only `intent`. A static recipe that states an
    /// intent nests this call, because no stored `execute` runs after it. The text then states no
    /// value that a later run would check.
    pub fn of_intent(intent: &[u8]) -> Result<Vec<u8>, SpecError> {
        let step = StepView { intent, ..BARE_STEP };
        let args = ExecuteArgsView {
            steps: alloc::vec![step],
            expires_at: 0,
            issued_at: 0,
            principal: None,
            relay_fee: None,
            guards: Vec::new(),
            labels: None,
        };

        args.instruction_data()
    }
}

#[cfg(test)]
#[path = "nested_call_tests.rs"]
mod tests;
