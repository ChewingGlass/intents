//! The implementation document as it is stored: the fixed part, the entry types, and their codes.

use crate::Entry;
use bytemuck::{Pod, Zeroable};

use super::shielded::ShieldedV1;
use super::stated_signers::StatedSignersV1;
use crate::code::wire_code;
use crate::layout::{Accounts, Index, InstructionAccounts, Range, Segments};
use crate::wire::{
    AccountKindV1, AuthorityV1, ComputeNodeV1, EventFieldV1, EventFilterV1, EventTypeV1, EventV1, FunderSlotV1,
    ImplementationInputKindV1, InputV1, LandedV1, LiteralV1, NameV1, OutcomeV1, PostConditionV1, ReadBindingV1,
    ReadInputV1, SourcedInputV1, StepInputV1, StepV1,
};
use crate::{Address, DocumentHeaderV1, DocumentIdV1, PoolRefV1, Table, Text, ValueRef};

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
        /// A read interface's outputs, computed from accounts (`DESIGN.md`, 4.20).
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

    /// A flow, a read, and remote outputs build no instructions.
    pub fn builds_instructions(self) -> bool {
        match self {
            Self::Static | Self::Program | Self::Remote | Self::RemoteTransaction | Self::Shielded => true,
            Self::Flow | Self::Read | Self::RemoteOutputs => false,
        }
    }
}

const _: () = assert!(core::mem::size_of::<ImplementationDocV1>() == 373);
const _: () = assert!(core::mem::align_of::<ImplementationDocV1>() == 1);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, implements) == 78);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, applies) == 193);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, stated_signers) == 268);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, own_inputs) == 273);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, flow_max_tier) == 291);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, shielded) == 292);
const _: () = assert!(core::mem::offset_of!(ImplementationDocV1, pool) == 369);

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
        /// The account is owned by `owner` and holds, or does not hold,
        /// the Token-2022 extension that `AppliesV1::extension` names.
        HasExtension = 7,
        LacksExtension = 8,
    }
}

impl AppliesKind {
    /// Whether the kind compares an input with the `u64` bound that `AppliesV1::bound` holds.
    pub fn is_bound(self) -> bool {
        matches!(self, Self::InputAtLeast)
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
    pub name: Text,
    pub message: Text,
    pub url: Text,
    pub applies: Table<AppliesV1>,
    /// The message that a client shows when an `applies` check fails, one for each check.
    pub applies_messages: Table<Text>,
    pub post_conditions: Table<PostConditionV1>,
    pub addresses: Table<Address>,
    pub accounts: Table<AccountV1>,
    pub seeds: Table<SegmentV1>,
    pub instructions: Table<InstructionV1>,
    pub instruction_accounts: Table<u8>,
    pub segments: Table<SegmentV1>,
    pub output_bindings: Table<OutputBindingV1>,
    pub literals: Table<LiteralV1>,
    pub names: Table<NameV1>,
    pub events: Table<EventV1>,
    pub event_fields: Table<EventFieldV1>,
    pub event_types: Table<EventTypeV1>,
    pub landed: Table<LandedV1>,
    pub event_filters: Table<EventFilterV1>,
    pub outcomes: Table<OutcomeV1>,
    pub outcome_outputs: Table<LandedV1>,
    pub compute_nodes: Table<ComputeNodeV1>,
    /// One node index, a `u8`, for each output of the interface, in order. Empty unless the recipe
    /// is a read.
    pub computed_outputs: Table<u8>,
    pub read_bindings: Table<ReadBindingV1>,
    pub funder_slots: Table<FunderSlotV1>,
    pub account_kinds: Table<AccountKindV1>,
    pub authorities: Table<AuthorityV1>,
    pub stated_signers: StatedSignersV1,
    pub own_inputs: Table<InputV1>,
    pub own_input_kinds: Table<ImplementationInputKindV1>,
    pub own_input_sources: Table<SourcedInputV1>,
    /// The inputs of every read binding, as each binding's range names them.
    pub read_inputs: Table<ReadInputV1>,
    pub steps: Table<StepV1>,
    pub step_inputs: Table<StepInputV1>,
    /// The worst tier of a flow's step implementations. The service refuses a step above it, so a
    /// new step version cannot raise the tier that the interface approved.
    pub flow_max_tier: u8,
    pub shielded: ShieldedV1,
    pub pool: PoolRefV1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct AppliesV1 {
    pub kind: u8,
    pub value: crate::layout::Checked<ValueRef, 2>,
    /// An address index: the owner for an owner check, and the address of `InputEquals` and
    /// `InputNotEquals`.
    pub owner: u8,
    pub discriminator_len: u8,
    /// An owner check's discriminator, a bound check's bound as a little-endian `u64`, or an
    /// extension check's type as a little-endian `u16`.
    pub discriminator: [u8; 8],
}

impl AppliesV1 {
    /// The bound of `InputAtLeast`.
    pub fn bound(&self) -> u64 {
        u64::from_le_bytes(self.discriminator)
    }

    /// The extension type of `HasExtension` and `LacksExtension`, as Token-2022 numbers it.
    pub fn extension(&self) -> u16 {
        let [low, high, ..] = self.discriminator;

        u16::from_le_bytes([low, high])
    }
}

/// The bytes of an extension check's type, as `AppliesV1::discriminator_len` counts them.
pub const EXTENSION_BYTES: u8 = 2;

/// `payload` holds the source data, laid out as `AddressSource` reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct AccountV1 {
    pub name: Text,
    pub flags: u8,
    pub source: u8,
    pub payload: [u8; 6],
}

/// One entry of the segments table or the seeds table. `payload` holds the source data, laid out
/// as `Segment` reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct SegmentV1 {
    pub source: u8,
    pub encoding: u8,
    pub payload: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct InstructionV1 {
    pub program: Index<Accounts>,
    pub accounts: Range<InstructionAccounts>,
    pub segments: Range<Segments>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct OutputBindingV1 {
    /// An output of the interface.
    pub output: u8,
    pub account: Index<Accounts>,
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
    fn applies_codes_are_pinned() {
        let codes = [
            AppliesKind::Owner,
            AppliesKind::InputPresent,
            AppliesKind::InputAbsent,
            AppliesKind::InputEquals,
            AppliesKind::InputNotEquals,
            AppliesKind::InputAtLeast,
            AppliesKind::HasExtension,
            AppliesKind::LacksExtension,
        ]
        .map(u8::from);

        assert_eq!(codes, [1, 2, 3, 4, 5, 6, 7, 8]);
    }
}
