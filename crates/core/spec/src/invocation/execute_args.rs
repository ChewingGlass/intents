//! The arguments of the registry's `execute`, read in place from its instruction data. The planner
//! writes an [`ExecuteArgsView`], and the verifier, the service and the tests read one. The registry
//! reads the same bytes with Anchor, and a registry test checks that the two decoders agree.
//!
//! allow-verbose: this is the wire layout that the planner, the verifier-wasm and the service write and read.
//! The data is the 8-byte `EXECUTE` discriminator, then in borsh: the steps (a `u32` count, then per
//! step `intent`, `outputs`, `builder_stated` as `Vec<u8>`, `rent_cap: u64`, `accounts` as
//! `Vec<u8>`, `chain_len: u8`, `supplied` and `nested_calls` as `Vec<u8>`, `builder_program_data: u8`, and
//! `chained: Option<Vec<ChainedInputV1>>`),
//! `expires_at: u64`, `issued_at: u64`, `principal: Option<u8>`, `relay_fee: Option<u64>`, the guards
//! (a `u32` count, then per guard a `u8` counter position and `tail` as `Vec<u8>`), and
//! `labels: Option<LabelHints>`.
//!
//! With a principal, the remaining account at [`OWN_SCOPE_POSITION`] is the principal's own scope.

#[cfg(not(target_os = "solana"))]
use alloc::vec::Vec;
use core::marker::PhantomData;
use core::mem::size_of;

use super::cursor::ByteCursor;
#[cfg(not(target_os = "solana"))]
use super::{count, write_vec};
use crate::wire::{Index, Inputs, MeasuredOutputs, PodU16, Steps};
use crate::{Address, Entry, SpecError};

/// The position in the remaining accounts of `execute` of the principal's own scope, when the call
/// has a principal. The registry reads the scope there and does not derive its address.
pub const OWN_SCOPE_POSITION: u8 = 0;

/// The accounts of `execute` before the remaining accounts: the fee payer, the rent payer and the
/// System program.
pub const EXECUTE_FIXED_ACCOUNTS: usize = 3;

/// One step of `execute`, borrowed from its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepView<'a> {
    pub intent: &'a [u8],
    /// The interface's outputs, each in borsh.
    pub outputs: &'a [u8],
    /// The bytes that a builder call passes as `{builder.bumps}`.
    pub builder_stated: &'a [u8],
    pub rent_cap: u64,
    /// The position of each account of the step in the remaining accounts of `execute`.
    pub accounts: &'a [u8],
    pub chain_len: AccountCount,
    /// `IndexedInstructions` over the step's accounts, or empty.
    pub supplied: &'a [u8],
    /// The nested calls ([`NestedCallView::list`](super::nested_call::NestedCallView::list)).
    pub nested_calls: &'a [u8],
    /// How many program data accounts of builders end the step's accounts.
    pub builder_program_data: AccountCount,
    /// The inputs that read an earlier step, in ascending order of `input`. An `Option` costs a step that
    /// has none one byte, and an empty list costs four.
    pub chained: Option<&'a [ChainedInputV1]>,
}

/// An input that takes the amount that an earlier step of the bundle adds. The intent states zero for
/// it. `execute` replaces the zero with the measured output of the earlier step.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable, Entry)]
pub struct ChainedInputV1 {
    pub input: Index<Inputs>,
    /// The earlier step.
    pub step: Index<Steps>,
    /// The measured output of the earlier step's interface.
    pub output: Index<MeasuredOutputs>,
}

const _: () = {
    assert!(size_of::<ChainedInputV1>() == 3);
};

/// One guard entry of `execute`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuardView<'a> {
    /// The guard's counter in the remaining accounts.
    pub counter: AccountSlot,
    /// The positions of the accounts that the guard reads after the tracked accounts.
    pub tail: &'a [u8],
}

/// The arguments of `execute`, read in place. The steps and the guards stay in the data, so a
/// program reads them without a copy.
#[derive(Clone, Copy)]
pub struct ExecuteArgsInPlace<'a> {
    pub steps: Entries<'a, StepView<'a>>,
    pub expires_at: u64,
    pub issued_at: u64,
    pub principal: Option<AccountSlot>,
    pub relay_fee: Option<u64>,
    pub guards: Entries<'a, GuardView<'a>>,
    pub labels: Option<LabelHintsView<'a>>,
}

impl<'a> ExecuteArgsInPlace<'a> {
    /// The whole of `data`, which follows the discriminator, must be the arguments.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(data, SpecError::Truncated);
        let args = Self {
            steps: Entries::read(&mut cursor)?,
            expires_at: cursor.u64()?,
            issued_at: cursor.u64()?,
            principal: cursor.option_tag()?.then(|| cursor.byte().map(AccountSlot::new)).transpose()?,
            relay_fee: cursor.option_tag()?.then(|| cursor.u64()).transpose()?,
            guards: Entries::read(&mut cursor)?,
            labels: LabelHintsView::read_option(&mut cursor)?,
        };

        cursor.finish()?;

        Ok(args)
    }
}

/// An entry of a borsh list in the arguments of `execute`.
pub trait ReadEntry<'a>: Sized {
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError>;
}

/// A borsh list read in place: a `u32` count, then the entries. The read of the list reads each
/// entry once, so a later read of an entry fails only on bytes that changed.
#[derive(Clone, Copy)]
pub struct Entries<'a, T> {
    cursor: ByteCursor<'a, SpecError>,
    remaining: usize,
    entry: PhantomData<T>,
}

impl<'a, T: ReadEntry<'a>> Entries<'a, T> {
    /// Reads the list and leaves `cursor` after its last entry.
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let remaining = usize::try_from(cursor.u32()?).map_err(|_| SpecError::OutOfBounds)?;
        let entries = Self { cursor: *cursor, remaining, entry: PhantomData };
        (0..remaining).try_for_each(|_| T::read(cursor).map(drop))?;

        Ok(entries)
    }

    pub fn len(&self) -> usize {
        self.remaining
    }

    pub fn is_empty(&self) -> bool {
        self.remaining == 0
    }
}

impl<'a, T: ReadEntry<'a>> Iterator for Entries<'a, T> {
    type Item = Result<T, SpecError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.remaining = self.remaining.checked_sub(1)?;
        let entry = T::read(&mut self.cursor);

        if entry.is_err() {
            self.remaining = 0;
        }

        Some(entry)
    }
}

/// The arguments of `execute`, with the bytes of each step and guard borrowed. The planner writes
/// one. A program reads [`ExecuteArgsInPlace`].
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecuteArgsView<'a> {
    pub steps: Vec<StepView<'a>>,
    pub expires_at: u64,
    pub issued_at: u64,
    pub principal: Option<AccountSlot>,
    pub relay_fee: Option<u64>,
    pub guards: Vec<GuardView<'a>>,
    pub labels: Option<LabelHintsView<'a>>,
}

#[cfg(not(target_os = "solana"))]
impl<'a> ExecuteArgsView<'a> {
    /// The whole of `data`, which follows the discriminator, must be the arguments.
    pub fn parse(data: &'a [u8]) -> Result<Self, SpecError> {
        let args = ExecuteArgsInPlace::parse(data)?;

        Ok(Self {
            steps: args.steps.collect::<Result<_, _>>()?,
            expires_at: args.expires_at,
            issued_at: args.issued_at,
            principal: args.principal,
            relay_fee: args.relay_fee,
            guards: args.guards.collect::<Result<_, _>>()?,
            labels: args.labels,
        })
    }

    /// The discriminator and the arguments.
    pub fn instruction_data(&self) -> Result<Vec<u8>, SpecError> {
        let mut data = crate::EXECUTE.to_vec();
        data.extend_from_slice(&count(self.steps.len())?);
        self.steps.iter().try_for_each(|step| step.write(&mut data))?;
        data.extend_from_slice(&self.expires_at.to_le_bytes());
        data.extend_from_slice(&self.issued_at.to_le_bytes());
        write_option(&mut data, self.principal.map(|slot| [slot.get()]));
        write_option(&mut data, self.relay_fee.map(u64::to_le_bytes));
        data.extend_from_slice(&count(self.guards.len())?);
        for guard in &self.guards {
            data.push(guard.counter.get());
            write_vec(&mut data, guard.tail)?;
        }

        LabelHintsView::write_option(self.labels, &mut data)?;

        Ok(data)
    }
}

impl<'a> ReadEntry<'a> for StepView<'a> {
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        Ok(Self {
            intent: cursor.u32_vec()?,
            outputs: cursor.u32_vec()?,
            builder_stated: cursor.u32_vec()?,
            rent_cap: cursor.u64()?,
            accounts: cursor.u32_vec()?,
            chain_len: AccountCount::new(cursor.byte()?),
            supplied: cursor.u32_vec()?,
            nested_calls: cursor.u32_vec()?,
            builder_program_data: AccountCount::new(cursor.byte()?),
            chained: cursor.option_tag()?.then(|| counted_slice(cursor)).transpose()?,
        })
    }
}

impl StepView<'_> {
    #[cfg(not(target_os = "solana"))]
    pub(crate) fn write(&self, data: &mut Vec<u8>) -> Result<(), SpecError> {
        [self.intent, self.outputs, self.builder_stated].into_iter().try_for_each(|bytes| write_vec(data, bytes))?;
        data.extend_from_slice(&self.rent_cap.to_le_bytes());
        write_vec(data, self.accounts)?;
        data.push(self.chain_len.get());
        write_vec(data, self.supplied)?;
        write_vec(data, self.nested_calls)?;
        data.push(self.builder_program_data.get());

        if let Some(chained) = self.chained {
            data.push(1);
            data.extend_from_slice(&count(chained.len())?);
            data.extend_from_slice(bytemuck::cast_slice(chained));
        } else {
            data.push(0);
        }

        Ok(())
    }
}

impl<'a> ReadEntry<'a> for GuardView<'a> {
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        Ok(Self { counter: AccountSlot::new(cursor.byte()?), tail: cursor.u32_vec()? })
    }
}

/// A `u32` count, then that many entries.
pub(super) fn counted_slice<'a, T: bytemuck::AnyBitPattern>(
    cursor: &mut ByteCursor<'a, SpecError>,
) -> Result<&'a [T], SpecError> {
    let count = usize::try_from(cursor.u32()?).map_err(|_| SpecError::OutOfBounds)?;
    let len = count.checked_mul(size_of::<T>()).ok_or(SpecError::OutOfBounds)?;

    bytemuck::try_cast_slice(cursor.take(len)?).map_err(|_| SpecError::Truncated)
}

#[cfg(not(target_os = "solana"))]
pub(super) fn write_option<const N: usize>(data: &mut Vec<u8>, value: Option<[u8; N]>) {
    match value {
        None => data.push(0),
        Some(bytes) => {
            data.push(1);
            data.extend_from_slice(&bytes);
        }
    }
}

/// The registry's `LabelHints`: the signer's label book and the entries of it that the text prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelHintsView<'a> {
    pub book: Address,
    pub entries: &'a [PodU16],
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
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let book = Address(*cursor.array::<32>()?);

        Ok(Self { book, entries: counted_slice(cursor)? })
    }

    pub(super) fn read_option(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Option<Self>, SpecError> {
        cursor.option_tag()?.then(|| Self::read(cursor)).transpose()
    }

    #[cfg(not(target_os = "solana"))]
    pub(super) fn write_option(labels: Option<Self>, data: &mut Vec<u8>) -> Result<(), SpecError> {
        write_option(data, labels.map(|labels| labels.book.0));
        let Some(labels) = labels else { return Ok(()) };
        data.extend_from_slice(&count(labels.entries.len())?);
        data.extend_from_slice(bytemuck::cast_slice(labels.entries));

        Ok(())
    }
}

#[cfg(test)]
#[path = "execute_args_tests.rs"]
mod tests;
