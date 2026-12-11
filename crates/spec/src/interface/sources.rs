//! Where a client takes each input's value from (`DESIGN.md`, 4.21): a read interface's output, a
//! default that the person can change, or a fresh key. No one signs them and no check reads them,
//! because the postconditions bound every value whatever its source.

use bytemuck::{Pod, Zeroable};

use super::view::Interface;
#[cfg(not(target_os = "solana"))]
use super::wire::InputV1;
use crate::wire::DocumentRefV1;
#[cfg(not(target_os = "solana"))]
use crate::{
    code::wire_code,
    counts::{check_index, Counts},
    input_checks::{check_one_source_each, check_read_inputs},
    refs::InputTable,
    Place, ValueRef, ValueSource, ValueType,
};
use crate::{PoolRefV1, RangeV1, SpecError, ValueRefV1};

/// A read interface that the client runs before it plans, by name. `interface` names the lowest
/// version that it accepts, as `implements` does.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InterfaceReadV1 {
    pub name: PoolRefV1,
    pub interface: DocumentRefV1,
    /// A range of the read inputs.
    pub inputs: RangeV1,
}

/// An input of the read interface, by name, bound to an input of this interface or a literal.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ReadInputV1 {
    pub name: PoolRefV1,
    pub value: ValueRefV1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InputSourceV1 {
    pub input: u8,
    pub kind: u8,
    pub payload: [u8; 6],
}

const _: () = assert!(core::mem::size_of::<InterfaceReadV1>() == 80);
const _: () = assert!(core::mem::offset_of!(InterfaceReadV1, interface) == 4);
const _: () = assert!(core::mem::offset_of!(InterfaceReadV1, inputs) == 78);
const _: () = assert!(core::mem::size_of::<ReadInputV1>() == 6);
const _: () = assert!(core::mem::size_of::<InputSourceV1>() == 8);
const _: () = assert!(core::mem::align_of::<InterfaceReadV1>() == 1);
const _: () = assert!(core::mem::align_of::<InputSourceV1>() == 1);

#[cfg(not(target_os = "solana"))]
wire_code! {
    pub enum InputSourceKind {
        /// The payload holds the read's index and the output's name.
        From = 1,
        /// The payload holds a `ValueRefV1`: another input, or a literal.
        Default = 2,
        New = 3,
    }
}

/// A decoded [`InputSourceV1`].
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputSource {
    /// The client fills the input from output `output` of read `read`, and never asks the person.
    From { read: u8, output: PoolRefV1 },
    /// The client fills the input with this value and offers it as an option the person can change.
    Default(ValueRef),
    /// The client makes a fresh key for the input, which signs.
    New,
}

#[cfg(not(target_os = "solana"))]
impl InputSourceV1 {
    pub fn new(input: u8, source: InputSource) -> Self {
        let (kind, payload) = match source {
            InputSource::From { read, output } => {
                let [offset_low, offset_high] = output.offset.get().to_le_bytes();
                let [len_low, len_high] = output.len.get().to_le_bytes();

                (InputSourceKind::From, [read, offset_low, offset_high, len_low, len_high, 0])
            }
            InputSource::Default(value) => {
                let ValueRefV1 { source, index } = value.into();

                (InputSourceKind::Default, [source, index, 0, 0, 0, 0])
            }
            InputSource::New => (InputSourceKind::New, [0; 6]),
        };

        Self { input, kind: kind.into(), payload }
    }

    pub fn source(&self) -> Result<InputSource, SpecError> {
        let [first, second, third, fourth, fifth, sixth] = self.payload;
        let unused = match InputSourceKind::try_from(self.kind)? {
            InputSourceKind::From => {
                let output = PoolRefV1 {
                    offset: crate::PodU16::new(u16::from_le_bytes([second, third])),
                    len: crate::PodU16::new(u16::from_le_bytes([fourth, fifth])),
                };

                return check_unused(&[sixth]).map(|()| InputSource::From { read: first, output });
            }
            InputSourceKind::Default => {
                let value = ValueRef::try_from(ValueRefV1 { source: first, index: second })?;

                return check_unused(&[third, fourth, fifth, sixth]).map(|()| InputSource::Default(value));
            }
            InputSourceKind::New => self.payload,
        };

        check_unused(&unused).map(|()| InputSource::New)
    }
}

/// A byte that a variant does not use is zero, so one source has one encoding.
#[cfg(not(target_os = "solana"))]
fn check_unused(bytes: &[u8]) -> Result<(), SpecError> {
    match bytes.iter().all(|byte| *byte == 0) {
        true => Ok(()),
        false => Err(SpecError::BadCode),
    }
}

impl<'a> Interface<'a> {
    #[cfg(not(target_os = "solana"))]
    pub fn reads(&self) -> Result<&'a [InterfaceReadV1], SpecError> {
        self.table(self.fixed().reads)
    }

    /// The bound inputs of read `read`.
    #[cfg(not(target_os = "solana"))]
    pub fn read_inputs(&self, read: &InterfaceReadV1) -> Result<&'a [ReadInputV1], SpecError> {
        let all: &[ReadInputV1] = self.table(self.fixed().read_inputs)?;

        all.get(read.inputs.within(all.len())?).ok_or(SpecError::BadIndex)
    }

    pub fn input_sources(&self) -> Result<&'a [InputSourceV1], SpecError> {
        self.table(self.fixed().input_sources)
    }

    /// The source of input `input`, or `None` when the person states it.
    #[cfg(not(target_os = "solana"))]
    pub fn input_source(&self, input: u8) -> Result<Option<InputSource>, SpecError> {
        self.input_sources()?.iter().find(|entry| entry.input == input).map(InputSourceV1::source).transpose()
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
        let repeated = reads.iter().skip(position.saturating_add(1)).any(|other| self.text(other.name) == Ok(name));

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
    fn check_input_source(&self, counts: Counts, entry: &InputSourceV1) -> Result<(), SpecError> {
        let inputs = self.inputs()?;
        check_index(entry.input, inputs.len())?;
        let input = inputs.get(usize::from(entry.input)).ok_or(SpecError::BadIndex)?;
        let value_type = input.value_type()?;

        let fits = match entry.source()? {
            InputSource::New => input.signer() && is_key(value_type),
            InputSource::From { read, output } => {
                check_index(read, self.reads()?.len())?;
                let name = self.text(output)?;

                !input.signer() && !self.is_read() && crate::is_id_part(name)
            }
            InputSource::Default(value) => {
                self.check_bound_value(counts, value)?;

                !input.signer()
                    && value != (ValueRef { source: ValueSource::Input, index: entry.input })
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
        let output = PoolRefV1 { offset: crate::PodU16::new(300), len: crate::PodU16::new(6) };
        let sources = [
            InputSource::From { read: 1, output },
            InputSource::Default(ValueRef { source: ValueSource::Literal, index: 2 }),
            InputSource::New,
        ];

        for source in sources {
            assert_eq!(InputSourceV1::new(4, source).source(), Ok(source));
        }
    }

    #[test]
    fn refuses_a_stray_payload_byte() {
        let entry = InputSourceV1 { input: 0, kind: InputSourceKind::New.into(), payload: [0, 0, 0, 0, 0, 1] };

        assert_eq!(entry.source(), Err(SpecError::BadCode));
    }
}
