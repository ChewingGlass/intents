//! Where a client takes each input's value from (`DESIGN.md`, 4.21): a read interface's output, a
//! default that the person can change, or a fresh key. No one signs them and no check reads them,
//! because the postconditions bound every value whatever its source.

use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use super::view::Interface;
#[cfg(not(target_os = "solana"))]
use super::wire::InputV1;
use crate::layout::{Checked, Zero, Zero1, Zero4, Zero6};
use crate::layout::{Index, Inputs, Range, ReadInputs, Reads};
use crate::wire::DocumentRefV1;
#[cfg(not(target_os = "solana"))]
use crate::{
    counts::Counts,
    input_checks::{check_one_source_each, check_read_inputs},
    refs::InputTable,
    repeat::repeated_after,
    Place, SpecError, ValueSource, ValueType,
};
use crate::{Text, ValueRef, ValueRefV1};

/// A read interface that the client runs before it plans, by name. `interface` names the lowest
/// version that it accepts, as `implements` does.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InterfaceReadV1 {
    pub name: Text,
    pub interface: DocumentRefV1,
    pub inputs: Range<ReadInputs>,
}

/// An input of the read interface, by name, bound to an input of this interface or a literal.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ReadInputV1 {
    pub name: Text,
    pub value: ValueRefV1,
}

/// The source of input `input`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct SourcedInputV1 {
    pub input: Index<Inputs>,
    pub source: Checked<InputSource, 7>,
}

/// Where a client takes an input's value from.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum InputSource {
    /// The client fills the input from output `output` of read `read`, and never asks the person.
    From { read: Index<Reads>, output: Text, zero: Zero1 } = 1,
    /// The client fills the input with this value and offers it as an option the person can change.
    Default { value: ValueRefV1, zero: Zero4 } = 2,
    /// The client makes a fresh key for the input, which signs.
    New(Zero6) = 3,
}

const _: () = assert!(core::mem::size_of::<InputSource>() == 7);

impl InputSource {
    pub const NEW: Self = Self::New(Zero6(Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero));

    pub fn read(read: Index<Reads>, output: Text) -> Self {
        Self::From { read, output, zero: Zero1(Zero::Zero) }
    }

    pub fn default_value(value: ValueRef) -> Self {
        Self::Default { value: value.into(), zero: Zero4(Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero) }
    }
}

const _: () = assert!(core::mem::size_of::<InterfaceReadV1>() == 80);
const _: () = assert!(core::mem::offset_of!(InterfaceReadV1, interface) == 4);
const _: () = assert!(core::mem::offset_of!(InterfaceReadV1, inputs) == 78);
const _: () = assert!(core::mem::size_of::<ReadInputV1>() == 6);
const _: () = assert!(core::mem::size_of::<SourcedInputV1>() == 8);
const _: () = assert!(core::mem::align_of::<InterfaceReadV1>() == 1);
const _: () = assert!(core::mem::align_of::<SourcedInputV1>() == 1);

impl SourcedInputV1 {
    pub fn new(input: u8, source: InputSource) -> Self {
        Self { input: Index::new(input), source: Checked::new(source) }
    }
}

impl<'a> Interface<'a> {
    /// The source of input `input`, or `None` when the person states it.
    #[cfg(not(target_os = "solana"))]
    pub fn input_source(&self, input: u8) -> Result<Option<InputSource>, SpecError> {
        self.input_sources()?
            .iter()
            .find(|entry| u8::from(entry.input) == input)
            .map(|entry| entry.source.get())
            .transpose()
    }

    /// Each reference resolves, each name is text, and each value fits the input it fills. A read
    /// interface takes only defaults, because a read runs before nothing.
    #[cfg(not(target_os = "solana"))]
    pub(super) fn check_sources(&self, counts: Counts) -> Result<(), SpecError> {
        let reads = self.reads()?;
        let sources = self.input_sources()?;

        if self.is_read() && !reads.is_empty() {
            return Err(SpecError::BadCode);
        }

        reads.iter().enumerate().try_for_each(|(position, read)| self.check_read_source(counts, position, read))?;
        check_one_source_each(sources)?;

        sources.iter().try_for_each(|entry| self.check_input_source(counts, entry))
    }

    #[cfg(not(target_os = "solana"))]
    fn check_read_source(&self, counts: Counts, position: usize, read: &InterfaceReadV1) -> Result<(), SpecError> {
        let reads = self.reads()?;
        let name = self.text(read.name)?;
        let repeated = repeated_after(reads, position, |read| self.text(read.name));

        if repeated || crate::name::check_id_part(name).is_err() || read.interface.is_empty() {
            return Err(SpecError::BadIndex);
        }

        crate::name::check_id_part(self.text(read.interface.name)?)?;

        check_read_inputs(self, counts, self.read_inputs(read)?, &[InputTable::Interface])
    }

    /// A default names an input of this interface, or a literal.
    #[cfg(not(target_os = "solana"))]
    fn check_bound_value(&self, counts: Counts, value: ValueRef) -> Result<(), SpecError> {
        counts.check_value(value)?;

        match Place::InputBound.allows(value.source) {
            true => Ok(()),
            false => Err(SpecError::BadIndex),
        }
    }

    /// A signer takes only a fresh key, and only a signer takes one, because a client signs only
    /// with a key that it holds.
    #[cfg(not(target_os = "solana"))]
    fn check_input_source(&self, counts: Counts, entry: &SourcedInputV1) -> Result<(), SpecError> {
        let input = self.entry(entry.input)?;
        let value_type = input.value_type()?;

        let fits = match entry.source.get()? {
            InputSource::New(_) => input.signer() && is_key(value_type),
            InputSource::From { read, output, .. } => {
                self.entry(read)?;
                let name = self.text(output)?;

                !input.signer() && !self.is_read() && crate::is_id_part(name)
            }
            InputSource::Default { value, .. } => {
                let value = ValueRef::try_from(value)?;
                self.check_bound_value(counts, value)?;

                !input.signer()
                    && value != (ValueRef { source: ValueSource::Input, index: entry.input.into() })
                    && self.value_type_of(value)? == value_type
            }
        };

        match fits {
            true => Ok(()),
            false => Err(SpecError::BadCode),
        }
    }

    /// The type of an input or a literal.
    #[cfg(not(target_os = "solana"))]
    fn value_type_of(&self, value: ValueRef) -> Result<ValueType, SpecError> {
        match value.source {
            ValueSource::Input => self.inputs()?.get(usize::from(value.index)).map(InputV1::value_type),
            ValueSource::Literal => {
                self.literals()?.get(usize::from(value.index)).map(|literal| ValueType::try_from(literal.value_type))
            }
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Bumps
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::ImplementationInput
            | ValueSource::StatedBuild => None,
        }
        .ok_or(SpecError::BadIndex)?
    }
}

#[cfg(not(target_os = "solana"))]
fn is_key(value_type: ValueType) -> bool {
    !value_type.array && value_type.base.is_key()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_source_round_trips() {
        let output = Text::new(300, 6);
        let sources = [
            InputSource::read(Index::new(1), output),
            InputSource::default_value(ValueRef { source: ValueSource::Literal, index: 2 }),
            InputSource::NEW,
        ];

        for source in sources {
            let bytes = bytemuck::bytes_of(&source);
            assert_eq!(bytemuck::checked::try_from_bytes::<InputSource>(bytes), Ok(&source));
        }
    }

    #[test]
    fn refuses_a_stray_payload_byte() {
        let read = |bytes: &[u8]| bytemuck::checked::try_from_bytes::<InputSource>(bytes).map(|_| ());

        assert!(read(&[3, 0, 0, 0, 0, 0, 1]).is_err());
        assert!(read(&[9, 0, 0, 0, 0, 0, 0]).is_err());
    }
}
