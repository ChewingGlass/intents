//! The arguments of the registry's `execute`, read in place from its instruction data. The planner
//! writes them with [`ExecuteArgsWriter`]. The verifier, the service and the tests read them with
//! [`ExecuteArgsView`]. The registry reads the same bytes with Anchor, and a registry test checks that
//! the two decoders agree.
//!
//! allow-verbose: this is the wire layout that the planner, the verifier-wasm and the service write and read.
//! The data is the 8-byte `EXECUTE` discriminator, then in borsh: the steps (a `u32` count, then per
//! step `intent`, `outputs`, `bumps`, `builder_bumps` as `Vec<u8>`, `rent_cap: u64`, `accounts` as
//! `Vec<u8>`, `chain_len: u8`, `supplied` as `Vec<u8>`, then `nested` and `builder_program_data`),
//! `expires_at: u64`, `issued_at: u64`, `principal: Option<u8>`, `relay_fee: Option<u64>`, the guards
//! (a `u32` count, then per guard a `u8` counter position and `tail` as `Vec<u8>`), and
//! `labels: Option<LabelHints>`.

#[cfg(not(target_os = "solana"))]
use alloc::vec::Vec;
use core::mem::size_of;

use super::cursor::ByteCursor;
use crate::wire::PodU16;
use crate::{Address, SpecError};

/// One step of `execute`, borrowed from its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepView<'a> {
    pub intent: &'a [u8],
    /// The interface's outputs, each in borsh.
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    pub rent_cap: u64,
    /// The position of each account of the step in the remaining accounts of `execute`.
    pub accounts: &'a [u8],
    pub chain_len: AccountCount,
    /// `IndexedInstructions` over the step's accounts, or empty.
    pub supplied: &'a [u8],
    /// `nested` and `builder_program_data` as the data holds them. [`NestedView::read`] decodes it.
    pub nested: &'a [u8],
}

/// One guard entry of `execute`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuardView<'a> {
    /// The guard's counter in the remaining accounts.
    pub counter: AccountSlot,
    /// The positions of the accounts that the guard reads after the tracked accounts.
    pub tail: &'a [u8],
}

/// The arguments of `execute`, borrowed from its data after the discriminator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecuteArgsView<'a> {
    step_count: u32,
    steps: &'a [u8],
    pub expires_at: u64,
    pub issued_at: u64,
    pub principal: Option<AccountSlot>,
    pub relay_fee: Option<u64>,
    guard_count: u32,
    guards: &'a [u8],
    pub labels: Option<LabelHintsView<'a>>,
}

impl<'a> ExecuteArgsView<'a> {
    /// The whole of `data` must be the arguments, with nothing after them.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(data, SpecError::Truncated);
        let step_count = cursor.u32()?;
        let steps = consumed(&mut cursor, |cursor| (0..step_count).try_for_each(|_| StepView::read(cursor).map(drop)))?;
        let expires_at = cursor.u64()?;
        let issued_at = cursor.u64()?;
        let principal = cursor.option_tag()?.then(|| cursor.byte().map(AccountSlot::new)).transpose()?;
        let relay_fee = cursor.option_tag()?.then(|| cursor.u64()).transpose()?;
        let guard_count = cursor.u32()?;
        let guards =
            consumed(&mut cursor, |cursor| (0..guard_count).try_for_each(|_| GuardView::read(cursor).map(drop)))?;
        let labels = cursor.option_tag()?.then(|| LabelHintsView::read(&mut cursor)).transpose()?;

        if !cursor.rest().is_empty() {
            return Err(SpecError::LengthMismatch);
        }

        Ok(Self { step_count, steps, expires_at, issued_at, principal, relay_fee, guard_count, guards, labels })
    }

    pub fn step_count(&self) -> u32 {
        self.step_count
    }

    pub fn steps(&self) -> impl Iterator<Item = Result<StepView<'a>, SpecError>> {
        let mut cursor = ByteCursor::new(self.steps, SpecError::Truncated);

        (0..self.step_count).map(move |_| StepView::read(&mut cursor))
    }

    pub fn guards(&self) -> impl Iterator<Item = Result<GuardView<'a>, SpecError>> {
        let mut cursor = ByteCursor::new(self.guards, SpecError::Truncated);

        (0..self.guard_count).map(move |_| GuardView::read(&mut cursor))
    }
}

impl<'a> StepView<'a> {
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        Ok(Self {
            intent: cursor.u32_vec()?,
            outputs: cursor.u32_vec()?,
            bumps: cursor.u32_vec()?,
            builder_bumps: cursor.u32_vec()?,
            rent_cap: cursor.u64()?,
            accounts: cursor.u32_vec()?,
            chain_len: AccountCount::new(cursor.byte()?),
            supplied: cursor.u32_vec()?,
            nested: consumed(cursor, skip_nested)?,
        })
    }

    #[cfg(not(target_os = "solana"))]
    pub fn nested(&self) -> Result<NestedView<'a>, SpecError> {
        let mut cursor = ByteCursor::new(self.nested, SpecError::Truncated);

        NestedView::read(&mut cursor)
    }
}

impl<'a> GuardView<'a> {
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        Ok(Self { counter: AccountSlot::new(cursor.byte()?), tail: cursor.u32_vec()? })
    }
}

/// The bytes that `read` takes from the front of `cursor`.
fn consumed<'a, T>(
    cursor: &mut ByteCursor<'a, SpecError>,
    read: impl FnOnce(&mut ByteCursor<'a, SpecError>) -> Result<T, SpecError>,
) -> Result<&'a [u8], SpecError> {
    let start = cursor.rest();
    read(cursor)?;
    let len = start.len().checked_sub(cursor.rest().len()).ok_or(SpecError::Truncated)?;

    start.get(..len).ok_or(SpecError::Truncated)
}

/// The arguments of `execute`, which [`Self::instruction_data`] writes with the discriminator.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecuteArgsWriter<'a> {
    pub steps: Vec<StepView<'a>>,
    pub expires_at: u64,
    pub issued_at: u64,
    pub principal: Option<AccountSlot>,
    pub relay_fee: Option<u64>,
    pub guards: Vec<GuardView<'a>>,
    pub labels: Option<LabelHintsView<'a>>,
}

#[cfg(not(target_os = "solana"))]
impl ExecuteArgsWriter<'_> {
    pub fn instruction_data(&self) -> Result<Vec<u8>, SpecError> {
        let mut data = crate::EXECUTE.to_vec();
        data.extend_from_slice(&count(self.steps.len())?);
        for step in &self.steps {
            write_step(&mut data, step)?;
        }

        data.extend_from_slice(&self.expires_at.to_le_bytes());
        data.extend_from_slice(&self.issued_at.to_le_bytes());
        write_option(&mut data, self.principal.map(|slot| [slot.get()]));
        write_option(&mut data, self.relay_fee.map(u64::to_le_bytes));
        data.extend_from_slice(&count(self.guards.len())?);
        for guard in &self.guards {
            data.push(guard.counter.get());
            write_vec(&mut data, guard.tail)?;
        }

        match &self.labels {
            None => data.push(0),
            Some(labels) => {
                data.push(1);
                data.extend_from_slice(&labels.book.0);
                data.extend_from_slice(&count(labels.entries.len())?);
                data.extend_from_slice(bytemuck::cast_slice(labels.entries));
            }
        }

        Ok(data)
    }
}

#[cfg(not(target_os = "solana"))]
fn write_step(data: &mut Vec<u8>, step: &StepView<'_>) -> Result<(), SpecError> {
    [step.intent, step.outputs, step.bumps, step.builder_bumps]
        .into_iter()
        .try_for_each(|bytes| write_vec(data, bytes))?;
    data.extend_from_slice(&step.rent_cap.to_le_bytes());
    write_vec(data, step.accounts)?;
    data.push(step.chain_len.get());
    write_vec(data, step.supplied)?;
    data.extend_from_slice(step.nested);

    Ok(())
}

#[cfg(not(target_os = "solana"))]
fn count(len: usize) -> Result<[u8; 4], SpecError> {
    u32::try_from(len).map(u32::to_le_bytes).map_err(|_| SpecError::OutOfBounds)
}

#[cfg(not(target_os = "solana"))]
fn write_vec(data: &mut Vec<u8>, bytes: &[u8]) -> Result<(), SpecError> {
    data.extend_from_slice(&count(bytes.len())?);
    data.extend_from_slice(bytes);

    Ok(())
}

#[cfg(not(target_os = "solana"))]
fn write_option<const N: usize>(data: &mut Vec<u8>, value: Option<[u8; N]>) {
    match value {
        None => data.push(0),
        Some(bytes) => {
            data.push(1);
            data.extend_from_slice(&bytes);
        }
    }
}

/// The registry's `nested` and `builder_program_data`, whose accounts end the instruction's
/// accounts in that order. `nested` is `NestedIntents` in borsh inside a `Vec<u8>`, or empty for
/// none.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NestedView<'a> {
    pub output_intents: Vec<OutputIntentView<'a>>,
    /// The build that the recipe's builder checks, as a borsh `Vec<u8>` with its length, as the
    /// builder reads it. The stated intent's two indexes follow the output intents' accounts.
    pub stated_build: Option<&'a [u8]>,
    pub builder_program_data: AccountCount,
    /// The three fields as the data holds them.
    pub bytes: &'a [u8],
}

/// The registry's `LabelHints`: the signer's label book and the entries of it that the text prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelHintsView<'a> {
    pub book: Address,
    pub entries: &'a [PodU16],
}

/// The registry's `OutputIntentArgsV1`.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputIntentView<'a> {
    pub accounts_len: AccountCount,
    pub chain_len: AccountCount,
    /// The rent payer's position in the accounts after the two indexes and the two versions.
    pub rent_payer: AccountSlot,
    pub intent: &'a [u8],
    /// The interface's outputs, each in borsh.
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    /// `IndexedInstructions`, which index the accounts after the two indexes and the two versions.
    pub instructions: &'a [u8],
}

/// A number of passed accounts that form one run, as the registry's `AccountCount` holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccountCount(u8);

impl AccountCount {
    pub const fn new(count: u8) -> Self {
        Self(count)
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    pub fn count(self) -> usize {
        usize::from(self.0)
    }

    /// The count of `len` accounts, or `None` when one byte cannot hold it.
    pub fn of_len(len: usize) -> Option<Self> {
        u8::try_from(len).ok().map(Self)
    }

    /// The run at the start of `accounts`, or `None` when `accounts` is shorter.
    pub fn first<T>(self, accounts: &[T]) -> Option<&[T]> {
        accounts.get(..self.count())
    }
}

/// The position of one account in a run of passed accounts, as the registry's `AccountSlot` holds
/// it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccountSlot(u8);

impl AccountSlot {
    pub const fn new(position: u8) -> Self {
        Self(position)
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    pub fn position(self) -> usize {
        usize::from(self.0)
    }
}

impl<'a> LabelHintsView<'a> {
    pub fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let book = Address(*cursor.array::<32>()?);
        let count = usize::try_from(cursor.u32()?).map_err(|_| SpecError::OutOfBounds)?;
        let len = count.checked_mul(size_of::<PodU16>()).ok_or(SpecError::OutOfBounds)?;
        let entries = bytemuck::try_cast_slice(cursor.take(len)?).map_err(|_| SpecError::Truncated)?;

        Ok(Self { book, entries })
    }
}

/// Reads past `nested` and `builder_program_data`, which only the registry reads in full.
pub fn skip_nested(cursor: &mut ByteCursor<'_, SpecError>) -> Result<(), SpecError> {
    cursor.u32_vec()?;

    cursor.byte().map(drop)
}

#[cfg(not(target_os = "solana"))]
impl<'a> NestedView<'a> {
    pub fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let start = cursor.rest();
        let encoded = cursor.u32_vec()?;
        let builder_program_data = AccountCount::new(cursor.byte()?);
        let (output_intents, stated_build) = match encoded.is_empty() {
            true => (Vec::new(), None),
            false => {
                let mut nested = ByteCursor::new(encoded, SpecError::Truncated);
                let count = nested.u32()?;
                let output_intents =
                    (0..count).map(|_| OutputIntentView::read(&mut nested)).collect::<Result<Vec<_>, _>>()?;
                let stated_build = nested.option_tag()?.then(|| with_length(&mut nested)).transpose()?;

                if !nested.rest().is_empty() {
                    return Err(SpecError::LengthMismatch);
                }

                (output_intents, stated_build)
            }
        };
        let read = start.len().checked_sub(cursor.rest().len()).ok_or(SpecError::Truncated)?;
        let bytes = start.get(..read).ok_or(SpecError::Truncated)?;

        Ok(Self { output_intents, stated_build, builder_program_data, bytes })
    }

    /// The stated intent's interface index and implementation index, or none.
    pub fn stated_indexes(&self) -> usize {
        match self.stated_build {
            None => 0,
            Some(_) => 2,
        }
    }

    /// How many accounts the nested intents take at the end of the instruction's accounts.
    pub fn accounts(&self) -> Result<usize, SpecError> {
        let fixed = self.stated_indexes().checked_add(self.builder_program_data.count());

        self.output_intents
            .iter()
            .try_fold(fixed.ok_or(SpecError::OutOfBounds)?, |total, output_intent| {
                total.checked_add(output_intent.accounts_len.count())
            })
            .ok_or(SpecError::OutOfBounds)
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a> OutputIntentView<'a> {
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let &[accounts_len, chain_len, rent_payer] = cursor.array::<3>()?;

        Ok(Self {
            accounts_len: AccountCount::new(accounts_len),
            chain_len: AccountCount::new(chain_len),
            rent_payer: AccountSlot::new(rent_payer),
            intent: cursor.u32_vec()?,
            outputs: cursor.u32_vec()?,
            bumps: cursor.u32_vec()?,
            builder_bumps: cursor.u32_vec()?,
            instructions: cursor.u32_vec()?,
        })
    }
}

/// The next borsh `Vec<u8>`, its length included.
#[cfg(not(target_os = "solana"))]
fn with_length<'a>(cursor: &mut ByteCursor<'a, SpecError>) -> Result<&'a [u8], SpecError> {
    let start = cursor.rest();
    let bytes = cursor.u32_vec()?;

    start.get(..bytes.len().checked_add(4).ok_or(SpecError::OutOfBounds)?).ok_or(SpecError::Truncated)
}

#[cfg(test)]
#[path = "execute_args_tests.rs"]
mod tests;
