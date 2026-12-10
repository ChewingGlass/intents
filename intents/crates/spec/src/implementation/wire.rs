//! The implementation document as it is stored: the fixed part, the entry types, and their codes.

use bytemuck::{Pod, Zeroable};

use super::shielded::ShieldedV1;
use super::stated_signers::StatedSignersV1;
use crate::code::wire_code;
use crate::{Address, DocumentHeaderV1, DocumentIdV1, PoolRefV1, RangeV1, SpecError, TableRefV1, ValueRef, ValueRefV1};

wire_code! {
    pub enum RecipeKind {
        Static = 1,
        Program = 2,
        /// An endpoint that returns instructions.
        Remote = 3,
        /// An endpoint that returns a whole transaction, which the provider signed (`DESIGN.md`, 4.16).
        RemoteTransaction = 4,
        /// A spend in a privacy pool (`DESIGN.md`, 4.17). Each instruction is a note, a deposit, or a
        /// withdrawal: its program is the pool, its one account is the owner or the public account,
        /// and its segments are the asset, the amount, and a note's data. The first account is the
        /// spender.
        Shielded = 5,
        /// Steps that each name an interface (`DESIGN.md`, 4.19).
        Flow = 6,
        /// A read interface's outputs as bytes of accounts (`DESIGN.md`, 4.20).
        Read = 7,
        /// An endpoint that returns a read interface's outputs.
        RemoteOutputs = 8,
    }
}

impl RecipeKind {
    /// The trust tier of `DESIGN.md`, 4.16: 1 when `begin_intent` rebuilds the instructions, 2 when
    /// only the assertions bound them, and 3 when only a simulation checks them. A shielded spend is 2:
    /// `begin_intent` limits it to the pool, and the assertions bound its public effects. A flow has
    /// no tier of its own. `Implementation::declared_flow_tier` reads the tier that its author states. A read proves
    /// nothing onchain, so its tier says only whom it trusts: the registry, or an operator.
    pub fn fixed_tier(self) -> Option<u8> {
        match self {
            Self::Static | Self::Program | Self::Read => Some(1),
            Self::Remote | Self::Shielded => Some(2),
            Self::RemoteTransaction | Self::RemoteOutputs => Some(3),
            Self::Flow => None,
        }
    }
}

const _: () = assert!(core::mem::size_of::<ImplementationDocV1>() == 379);
const _: () = assert!(core::mem::align_of::<ImplementationDocV1>() == 1);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, implements) == 78);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, applies) == 193);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, stated_signers) == 271);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, own_inputs) == 276);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, flow_max_tier) == 297);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, shielded) == 298);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, pool) == 375);

/// The worst trust tier.
pub const MAX_TIER: u8 = 3;

wire_code! {
    pub enum AccountSourceKind {
        Value = 1,
        Static = 2,
        Pda = 3,
        Ata = 4,
        AccountBytes = 5,
    }
}

wire_code! {
    pub enum SegmentSourceKind {
        Literal = 1,
        Reference = 2,
        AccountBytes = 3,
    }
}

wire_code! {
    pub enum Encoding {
        U8 = 1,
        U16Le = 2,
        U32Le = 3,
        U64Le = 4,
        U128Le = 5,
        I8 = 6,
        I16Le = 7,
        I32Le = 8,
        I64Le = 9,
        I128Le = 10,
        Bool = 11,
        Address = 12,
        Utf8 = 13,
        Borsh = 14,
    }
}

wire_code! {
    pub enum AppliesKind {
        Owner = 1,
        InputPresent = 2,
        InputAbsent = 3,
        InputEquals = 4,
        /// `owner` names the address that the input is not.
        InputNotEquals = 5,
        /// The unsigned input is at least the bound, in base units.
        InputAtLeast = 6,
        /// The unsigned input is at most the bound, in base units.
        InputAtMost = 7,
        /// The account is owned by `owner` and holds, or does not hold,
        /// the Token-2022 extension that `AppliesV1::extension` names.
        HasExtension = 8,
        LacksExtension = 9,
        /// The account is owned by `owner`, and at the offset of [`OptionEquals`] it
        /// holds a `COption` tag of 1 and then the address of the input that it names.
        OptionEquals = 10,
    }
}

impl AppliesKind {
    /// Whether the kind compares an input with the `u64` bound that `AppliesV1::bound` holds.
    pub fn is_bound(self) -> bool {
        matches!(self, Self::InputAtLeast | Self::InputAtMost)
    }

    /// Whether the kind reads a Token-2022 extension type from `AppliesV1::extension`.
    pub fn is_extension(self) -> bool {
        matches!(self, Self::HasExtension | Self::LacksExtension)
    }
}

pub(crate) const ACCOUNT_WRITABLE: u8 = 1;
pub(crate) const ACCOUNT_SIGNER: u8 = 2;
/// The account that pays for the stated intent, which a program recipe's builder states.
pub(crate) const ACCOUNT_STATED_PAYER: u8 = 4;
pub(crate) const MAX_ACCOUNT_BYTES: u8 = 32;
pub(crate) const MAX_DISCRIMINATOR: u8 = 8;

/// The fixed part. A table of a part that the recipe does not use is empty, and the flow's tier
/// and the shielded part are zero unless the recipe is theirs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ImplementationDocV1 {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    /// The interface and the lowest version of it that this implementation implements.
    pub implements: DocumentIdV1,
    /// The genesis hash of the cluster whose programs the implementation names.
    pub cluster: Address,
    pub recipe_kind: u8,
    pub name: PoolRefV1,
    pub message: PoolRefV1,
    pub url: PoolRefV1,
    pub applies: TableRefV1,
    /// One `PoolRefV1` for each `applies` check: the message that a client shows when it fails.
    pub applies_messages: TableRefV1,
    pub post_conditions: TableRefV1,
    pub addresses: TableRefV1,
    pub accounts: TableRefV1,
    pub seeds: TableRefV1,
    pub instructions: TableRefV1,
    pub instruction_accounts: TableRefV1,
    pub segments: TableRefV1,
    pub output_bindings: TableRefV1,
    pub literals: TableRefV1,
    pub names: TableRefV1,
    pub events: TableRefV1,
    pub event_fields: TableRefV1,
    pub event_types: TableRefV1,
    pub landed: TableRefV1,
    pub event_filters: TableRefV1,
    pub outcomes: TableRefV1,
    pub outcome_outputs: TableRefV1,
    pub compute_nodes: TableRefV1,
    /// One node index, a `u8`, for each output of the interface, in order. Empty unless the recipe
    /// is a read whose outputs are computed.
    pub computed_outputs: TableRefV1,
    /// One [`ReadOutputV1`](super::ReadOutputV1) for each output of a static read, in order.
    pub read_outputs: TableRefV1,
    pub read_bindings: TableRefV1,
    pub funder_slots: TableRefV1,
    pub account_kinds: TableRefV1,
    pub authorities: TableRefV1,
    pub stated_signers: StatedSignersV1,
    pub own_inputs: TableRefV1,
    pub own_input_kinds: TableRefV1,
    pub own_input_sources: TableRefV1,
    pub binding_inputs: TableRefV1,
    pub steps: TableRefV1,
    pub step_inputs: TableRefV1,
    pub conditions: TableRefV1,
    /// The worst tier of a flow's step implementations. The service refuses a step above it, so a
    /// new step version cannot raise the tier that the interface approved.
    pub flow_max_tier: u8,
    pub shielded: ShieldedV1,
    pub pool: PoolRefV1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AppliesV1 {
    pub kind: u8,
    pub value: ValueRefV1,
    /// An address index: the owner for an owner check, and the address of `InputEquals` and
    /// `InputNotEquals`.
    pub owner: u8,
    pub discriminator_len: u8,
    /// An owner check's discriminator, a bound check's bound as a little-endian `u64`, or an
    /// extension check's type as a little-endian `u16`.
    pub discriminator: [u8; 8],
}

impl AppliesV1 {
    /// The bound of `InputAtLeast` and `InputAtMost`.
    pub fn bound(&self) -> u64 {
        u64::from_le_bytes(self.discriminator)
    }

    /// The offset and the input of `OptionEquals`. The bytes after them are zero, so one check has
    /// one encoding.
    pub fn option_equals(&self) -> Result<OptionEquals, SpecError> {
        let [first, second, third, fourth, source, index, fifth, sixth] = self.discriminator;

        if self.discriminator_len != OPTION_EQUALS_BYTES || [fifth, sixth] != [0, 0] {
            return Err(SpecError::BadCode);
        }

        let input = ValueRef::try_from(ValueRefV1 { source, index })?;

        Ok(OptionEquals { offset: u32::from_le_bytes([first, second, third, fourth]), input })
    }

    /// The extension type of `HasExtension` and `LacksExtension`, as Token-2022 numbers it.
    pub fn extension(&self) -> u16 {
        let [low, high, ..] = self.discriminator;

        u16::from_le_bytes([low, high])
    }
}

/// The bytes of an extension check's type, as `AppliesV1::discriminator_len` counts them.
pub const EXTENSION_BYTES: u8 = 2;

/// The bytes of an `OptionEquals` check: the offset as a little-endian `u32`, then the input.
pub const OPTION_EQUALS_BYTES: u8 = 6;

/// The tag of a `COption` that holds a value, as a little-endian `u32`.
pub const COPTION_SOME: [u8; 4] = [1, 0, 0, 0];

/// What an `OptionEquals` check reads: a `COption<Address>` at `offset` of the account's data, and
/// the input that its address equals. A tag of 0 never holds, though an unset address is 32 zero
/// bytes, as the System program's address is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionEquals {
    pub offset: u32,
    pub input: ValueRef,
}

impl OptionEquals {
    /// The check's bytes in `AppliesV1::discriminator`.
    pub fn to_discriminator(self) -> [u8; 8] {
        let [first, second, third, fourth] = self.offset.to_le_bytes();
        let ValueRefV1 { source, index } = self.input.into();

        [first, second, third, fourth, source, index, 0, 0]
    }
}

/// `payload` holds the source data, laid out as `AddressSource` reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AccountV1 {
    pub name: PoolRefV1,
    pub flags: u8,
    pub source: u8,
    pub payload: [u8; 6],
}

/// One entry of the segments table or the seeds table. `payload` holds the source data, laid out
/// as `Segment` reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct SegmentV1 {
    pub source: u8,
    pub encoding: u8,
    pub payload: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InstructionV1 {
    /// An account index.
    pub program: u8,
    /// A range of the instruction accounts table.
    pub accounts: RangeV1,
    pub segments: RangeV1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct OutputBindingV1 {
    pub output: u8,
    pub account: u8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn entry_layouts_are_pinned() {
        assert_eq!(size_of::<AppliesV1>(), 13);
        assert_eq!(size_of::<AccountV1>(), 12);
        assert_eq!(size_of::<SegmentV1>(), 8);
        assert_eq!(size_of::<InstructionV1>(), 5);
        assert_eq!(size_of::<OutputBindingV1>(), 2);
    }

    #[test]
    fn the_option_equals_code_and_tag_are_pinned() {
        assert_eq!(u8::from(AppliesKind::OptionEquals), 10);
        assert_eq!((OPTION_EQUALS_BYTES, COPTION_SOME), (6, [1, 0, 0, 0]));
    }

    #[test]
    fn option_equals_refuses_a_stray_byte_and_another_length() {
        let input = ValueRef { source: crate::ValueSource::Input, index: 2 };
        let check = OptionEquals { offset: 4, input };
        let applies = AppliesV1 {
            kind: AppliesKind::OptionEquals.into(),
            discriminator_len: OPTION_EQUALS_BYTES,
            discriminator: check.to_discriminator(),
            ..AppliesV1::default()
        };
        assert_eq!(applies.option_equals(), Ok(check));

        let stray = AppliesV1 { discriminator: [4, 0, 0, 0, 1, 2, 0, 9], ..applies };
        assert_eq!(stray.option_equals(), Err(SpecError::BadCode));
        assert_eq!(AppliesV1 { discriminator_len: 8, ..applies }.option_equals(), Err(SpecError::BadCode));
    }

    mod properties {
        use super::super::*;
        use proptest::prelude::*;

        proptest! {
            #[test]
            fn arbitrary_option_equals_bytes_never_panic(discriminator in any::<[u8; 8]>(), len in any::<u8>()) {
                let applies = AppliesV1 { discriminator, discriminator_len: len, ..AppliesV1::default() };

                let _ = applies.option_equals();
            }

            #[test]
            fn an_option_equals_check_round_trips(offset in any::<u32>(), source in 0u8..=13, index in any::<u8>()) {
                let input = ValueRef::try_from(ValueRefV1 { source, index }).unwrap();
                let check = OptionEquals { offset, input };
                let applies = AppliesV1 {
                    discriminator_len: OPTION_EQUALS_BYTES,
                    discriminator: check.to_discriminator(),
                    ..AppliesV1::default()
                };

                prop_assert_eq!(applies.option_equals(), Ok(check));
            }
        }
    }
}
