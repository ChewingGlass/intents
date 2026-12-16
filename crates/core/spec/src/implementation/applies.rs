//! `applies` checks: what an implementation needs of its inputs and accounts before it applies.

use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use crate::layout::{Checked, ImplementationAddresses, Index, Zero10, Zero2, Zero7, Zero9};
use crate::{Entry, InputRef, PodU16, PodU64, SpecError, ValueRef};

/// The most bytes of an owner check's discriminator.
pub const MAX_DISCRIMINATOR_BYTES: usize = 8;

/// The first `len` bytes of an account's data. The bytes past `len` are zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct Discriminator {
    pub len: u8,
    pub bytes: [u8; MAX_DISCRIMINATOR_BYTES],
}

impl Discriminator {
    /// `None` when `prefix` is longer than 8 bytes.
    pub fn new(prefix: &[u8]) -> Option<Self> {
        let mut bytes = [0; MAX_DISCRIMINATOR_BYTES];
        bytes.get_mut(..prefix.len())?.copy_from_slice(prefix);

        Some(Self { len: u8::try_from(prefix.len()).ok()?, bytes })
    }

    /// The prefix, or `BadCode` when `len` is past 8 or a byte past `len` is not zero.
    pub fn prefix(&self) -> Result<&[u8], SpecError> {
        let (prefix, rest) = self.bytes.split_at_checked(usize::from(self.len)).ok_or(SpecError::BadCode)?;

        match rest.iter().all(|byte| *byte == 0) {
            true => Ok(prefix),
            false => Err(SpecError::BadCode),
        }
    }
}

/// One `applies` check, as an entry stores it. An owner check and an extension check read an
/// account, and the others read an input.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum Applies {
    /// `owner` owns the account `value`, and its data starts with `discriminator`.
    Owner {
        value: ValueRef,
        owner: Index<ImplementationAddresses>,
        discriminator: Discriminator,
    } = 1,
    InputPresent {
        input: InputRef,
        zero: Zero10,
    } = 2,
    InputAbsent {
        input: InputRef,
        zero: Zero10,
    } = 3,
    InputEquals {
        input: InputRef,
        address: Index<ImplementationAddresses>,
        zero: Zero9,
    } = 4,
    InputNotEquals {
        input: InputRef,
        address: Index<ImplementationAddresses>,
        zero: Zero9,
    } = 5,
    /// The unsigned input is at least `bound`, in base units.
    InputAtLeast {
        input: InputRef,
        bound: PodU64,
        zero: Zero2,
    } = 6,
    /// `owner` owns the account `value`, and it holds the Token-2022 extension `extension`.
    HasExtension {
        value: ValueRef,
        owner: Index<ImplementationAddresses>,
        extension: PodU16,
        zero: Zero7,
    } = 7,
    /// `owner` owns the account `value`, and it does not hold the Token-2022 extension `extension`.
    LacksExtension {
        value: ValueRef,
        owner: Index<ImplementationAddresses>,
        extension: PodU16,
        zero: Zero7,
    } = 8,
}

const _: () = assert!(core::mem::size_of::<Applies>() == 13);

/// The variant of an `Applies`, for a caller that decides by the variant alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppliesKind {
    Owner,
    InputPresent,
    InputAbsent,
    InputEquals,
    InputNotEquals,
    InputAtLeast,
    HasExtension,
    LacksExtension,
}

impl Applies {
    pub fn input_present(input: InputRef) -> Self {
        Self::InputPresent { input, zero: Zero10::default() }
    }

    pub fn input_absent(input: InputRef) -> Self {
        Self::InputAbsent { input, zero: Zero10::default() }
    }

    pub fn input_equals(input: InputRef, address: Index<ImplementationAddresses>) -> Self {
        Self::InputEquals { input, address, zero: Zero9::default() }
    }

    pub fn input_not_equals(input: InputRef, address: Index<ImplementationAddresses>) -> Self {
        Self::InputNotEquals { input, address, zero: Zero9::default() }
    }

    pub fn input_at_least(input: InputRef, bound: u64) -> Self {
        Self::InputAtLeast { input, bound: PodU64::new(bound), zero: Zero2::default() }
    }

    pub fn has_extension(value: ValueRef, owner: Index<ImplementationAddresses>, extension: u16) -> Self {
        Self::HasExtension { value, owner, extension: PodU16::new(extension), zero: Zero7::default() }
    }

    pub fn lacks_extension(value: ValueRef, owner: Index<ImplementationAddresses>, extension: u16) -> Self {
        Self::LacksExtension { value, owner, extension: PodU16::new(extension), zero: Zero7::default() }
    }

    pub fn kind(&self) -> AppliesKind {
        match self {
            Self::Owner { .. } => AppliesKind::Owner,
            Self::InputPresent { .. } => AppliesKind::InputPresent,
            Self::InputAbsent { .. } => AppliesKind::InputAbsent,
            Self::InputEquals { .. } => AppliesKind::InputEquals,
            Self::InputNotEquals { .. } => AppliesKind::InputNotEquals,
            Self::InputAtLeast { .. } => AppliesKind::InputAtLeast,
            Self::HasExtension { .. } => AppliesKind::HasExtension,
            Self::LacksExtension { .. } => AppliesKind::LacksExtension,
        }
    }

    /// The account or the input that the check reads.
    pub fn subject(&self) -> ValueRef {
        match *self {
            Self::Owner { value, .. } | Self::HasExtension { value, .. } | Self::LacksExtension { value, .. } => value,
            Self::InputPresent { input, .. }
            | Self::InputAbsent { input, .. }
            | Self::InputEquals { input, .. }
            | Self::InputNotEquals { input, .. }
            | Self::InputAtLeast { input, .. } => input.into(),
        }
    }

    /// The input that the check reads, or `None` for a check of an account.
    pub fn input(&self) -> Option<InputRef> {
        match *self {
            Self::InputPresent { input, .. }
            | Self::InputAbsent { input, .. }
            | Self::InputEquals { input, .. }
            | Self::InputNotEquals { input, .. }
            | Self::InputAtLeast { input, .. } => Some(input),
            Self::Owner { .. } | Self::HasExtension { .. } | Self::LacksExtension { .. } => None,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct AppliesV1 {
    pub applies: Checked<Applies, 13>,
}

impl AppliesV1 {
    pub fn new(applies: Applies) -> Self {
        Self { applies: Checked::new(applies) }
    }

    pub fn applies(&self) -> Result<Applies, SpecError> {
        self.applies.get()
    }
}

/// The inputs that the checks of some kinds read, one bit for each input of each table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckedInputs {
    interface: u64,
    implementation: u64,
}

impl CheckedInputs {
    /// A check that does not decode reads no input.
    pub fn of(applies: &[AppliesV1], kinds: &[AppliesKind]) -> Self {
        let bit = |index: u8| 1u64.checked_shl(u32::from(index)).unwrap_or(0);

        applies
            .iter()
            .filter_map(|stored| stored.applies().ok())
            .filter(|check| kinds.contains(&check.kind()))
            .filter_map(|check| check.input())
            .fold(Self::default(), |inputs, input| match input {
                InputRef::Interface(input) => Self { interface: inputs.interface | bit(input.into()), ..inputs },
                InputRef::Implementation(input) => {
                    Self { implementation: inputs.implementation | bit(input.into()), ..inputs }
                }
            })
    }

    pub fn contains(&self, input: InputRef) -> bool {
        let has = |bits: u64, index: u8| bits.checked_shr(u32::from(index)).is_some_and(|bits| bits & 1 == 1);

        match input {
            InputRef::Interface(input) => has(self.interface, input.into()),
            InputRef::Implementation(input) => has(self.implementation, input.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interface_input(index: u8) -> InputRef {
        InputRef::Interface(Index::new(index))
    }

    #[test]
    fn encoding_then_decoding_gives_the_same_check() {
        let account = ValueRef::Account(Index::new(2));
        let checks = [
            Applies::Owner {
                value: account,
                owner: Index::new(1),
                discriminator: Discriminator::new(&[1, 2, 3]).unwrap(),
            },
            Applies::input_present(interface_input(0)),
            Applies::input_absent(InputRef::Implementation(Index::new(1))),
            Applies::input_equals(interface_input(1), Index::new(3)),
            Applies::input_not_equals(interface_input(1), Index::new(3)),
            Applies::input_at_least(interface_input(4), u64::MAX),
            Applies::has_extension(account, Index::new(0), 1),
            Applies::lacks_extension(account, Index::new(0), 1),
        ];

        checks.into_iter().zip(1u8..).for_each(|(check, code)| {
            let stored = AppliesV1::new(check);

            assert_eq!(stored.applies(), Ok(check));
            assert_eq!(stored.applies.to_bytes()[0], code);
        });
    }

    #[test]
    fn refuses_an_input_check_of_a_value_that_is_not_an_input() {
        let present = [2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let account = [2, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

        assert_eq!(Checked::<Applies, 13>::from_bytes(present).get(), Ok(Applies::input_present(interface_input(0))));
        assert_eq!(Checked::<Applies, 13>::from_bytes(account).get(), Err(SpecError::BadCode));
    }

    #[test]
    fn a_discriminator_refuses_bytes_past_its_length() {
        let discriminator = Discriminator::new(&[7, 8]).unwrap();
        let stray = Discriminator { bytes: [7, 8, 1, 0, 0, 0, 0, 0], ..discriminator };
        let long = Discriminator { len: 9, ..discriminator };

        assert_eq!(discriminator.prefix(), Ok(&[7, 8][..]));
        assert_eq!(stray.prefix(), Err(SpecError::BadCode));
        assert_eq!(long.prefix(), Err(SpecError::BadCode));
        assert_eq!(Discriminator::new(&[0; 9]), None);
    }

    #[test]
    fn checked_inputs_hold_the_inputs_of_the_kinds_asked_for() {
        let implementation_input = InputRef::Implementation(Index::new(2));
        let applies = [
            AppliesV1::new(Applies::input_present(interface_input(1))),
            AppliesV1::new(Applies::input_absent(interface_input(3))),
            AppliesV1::new(Applies::input_present(implementation_input)),
        ];
        let present = CheckedInputs::of(&applies, &[AppliesKind::InputPresent]);

        assert!(present.contains(interface_input(1)) && present.contains(implementation_input));
        assert!(!present.contains(interface_input(3)) && !present.contains(InputRef::Implementation(Index::new(1))));
    }
}
