//! The implementation document as it is stored: the fixed part, the entry types, and their codes.

use crate::Entry;
use bytemuck::{Pod, Zeroable};

use super::account::AddressSource;
use super::segment::Segment;
use crate::wire::code::wire_code;
use crate::wire::{wire_flags, Accounts, Checked, Index, InstructionAccounts, Outputs, Range, Segments};
use crate::Text;

wire_code! {
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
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

/// The worst trust tier.
pub const MAX_TIER: u8 = 3;

wire_code! {
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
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

wire_flags! {
    pub struct AccountFlags {
        WRITABLE = 1,
        SIGNER = 2,
        /// The account that pays for the stated intent, which a program recipe's builder states.
        STATED_PAYER = 4,
    }
}

pub(crate) const MAX_ACCOUNT_BYTES: u8 = 32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct AccountV1 {
    pub name: Text,
    pub flags: AccountFlags,
    pub address: Checked<AddressSource, 7>,
}

/// One entry of the segments table or the seeds table.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct SegmentV1 {
    pub segment: Checked<Segment, 8>,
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
    pub output: Index<Outputs>,
    pub account: Index<Accounts>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn entry_layouts_are_pinned() {
        assert_eq!(size_of::<AccountV1>(), 12);
        assert_eq!(size_of::<SegmentV1>(), 8);
        assert_eq!(size_of::<InstructionV1>(), 5);
        assert_eq!(size_of::<OutputBindingV1>(), 2);
    }
}
