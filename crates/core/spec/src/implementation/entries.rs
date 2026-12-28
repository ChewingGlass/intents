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
        /// A read interface's outputs, computed from accounts (`DESIGN.md`, 4.20).
        Read = 7,
        /// An endpoint that returns a read interface's outputs.
        RemoteOutputs = 8,
    }
}

wire_code! {
    /// The trust tier of `DESIGN.md`, 4.16. A version index stores the code.
    pub enum Tier {
        /// `execute` builds the instructions.
        Built = 1,
        /// Only the assertions bound the instructions.
        Asserted = 2,
        /// Only a simulation checks the instructions.
        Simulated = 3,
    }
}

impl RecipeKind {
    /// A shielded spend is `Asserted`: `execute` limits it to the pool, and the assertions bound its
    /// public effects. A read proves nothing onchain, so its tier says only whom it trusts: the
    /// registry, or an operator.
    pub fn tier(self) -> Tier {
        match self {
            Self::Static | Self::Program | Self::Read => Tier::Built,
            Self::Remote | Self::Shielded => Tier::Asserted,
            Self::RemoteTransaction | Self::RemoteOutputs => Tier::Simulated,
        }
    }

    /// The parts of an implementation that a recipe of this kind fills. Each part that the kind
    /// does not use is empty, so a document has one encoding.
    pub const fn parts(self) -> RecipeParts {
        const BUILT: RecipeParts = RecipeParts {
            instructions: InstructionCount::AtLeastOne,
            url: false,
            shielded: false,
            builder_call: false,
            builds_instructions: true,
            own_inputs: true,
            compute: false,
        };

        const REMOTE: RecipeParts = RecipeParts { instructions: InstructionCount::None, url: true, ..BUILT };

        match self {
            Self::Static => BUILT,
            Self::Program => RecipeParts { instructions: InstructionCount::One, builder_call: true, ..BUILT },
            Self::Remote | Self::RemoteTransaction => REMOTE,
            Self::RemoteOutputs => RecipeParts { builds_instructions: false, ..REMOTE },
            Self::Shielded => RecipeParts { shielded: true, own_inputs: false, ..BUILT },
            Self::Read => {
                RecipeParts { instructions: InstructionCount::None, builds_instructions: false, compute: true, ..BUILT }
            }
        }
    }
}

/// How many instructions a recipe kind states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstructionCount {
    None,
    One,
    AtLeastOne,
}

impl InstructionCount {
    pub fn fits(self, count: usize) -> bool {
        match self {
            Self::None => count == 0,
            Self::One => count == 1,
            Self::AtLeastOne => count > 0,
        }
    }
}

/// What [`RecipeKind::parts`] says a recipe kind fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecipeParts {
    pub instructions: InstructionCount,
    pub url: bool,
    pub shielded: bool,
    /// One call of a builder, which can name bumps and a stated payer.
    pub builder_call: bool,
    /// Instructions whose accounts outputs bind and postconditions bound. Only such a recipe declares
    /// account kinds, and binds the reads of its inputs.
    pub builds_instructions: bool,
    pub own_inputs: bool,
    /// The compute nodes and the computed outputs of a read.
    pub compute: bool,
}

wire_code! {
    /// How an implementation runs. `execute` refuses a direct implementation, and `check_direct`
    /// refuses any other. A document without the byte holds zero, so it runs through `execute`.
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
    pub enum Runs {
        Execute = 0,
        Direct = 1,
    }
}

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
        /// The account that a program recipe's builder writes its result into. The registry passes it
        /// writable. Its address is the PDA `["result", rent payer]` of the builder program.
        RESULT = 8,
    }
}

pub(crate) const MAX_ACCOUNT_BYTES: u8 = 32;

/// An account of the recipe: the name that `{accounts.<name>}` names, its roles, and the source of
/// its address.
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

/// An instruction of the recipe. `program` is the account of the program that the instruction calls.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct InstructionV1 {
    pub program: Index<Accounts>,
    pub accounts: Range<InstructionAccounts>,
    pub segments: Range<Segments>,
}

/// Output `output` of the interface is the address of account `account`. A static recipe takes the
/// value from the account. For a program or a remote recipe, it checks the value that the builder
/// or the endpoint returns.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct OutputAccountV1 {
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
        assert_eq!(size_of::<OutputAccountV1>(), 2);
    }

    #[test]
    fn codes_and_flags_are_pinned() {
        assert_eq!([Runs::Execute.code(), Runs::Direct.code()], [0, 1]);
        assert_eq!([Tier::Built.code(), Tier::Asserted.code(), Tier::Simulated.code()], [1, 2, 3]);
        assert_eq!(AccountFlags::STATED_PAYER.bits(), 4);
        assert_eq!(AccountFlags::RESULT.bits(), 8);
    }

    /// Each row is the instruction count, then `url`, `shielded`, `builder_call`,
    /// `builds_instructions`, `own_inputs` and `compute`.
    #[test]
    fn the_parts_of_each_recipe_kind_are_pinned() {
        use InstructionCount::{AtLeastOne, None as Zero, One};

        let rows = [
            (RecipeKind::Static, AtLeastOne, [false, false, false, true, true, false]),
            (RecipeKind::Program, One, [false, false, true, true, true, false]),
            (RecipeKind::Remote, Zero, [true, false, false, true, true, false]),
            (RecipeKind::RemoteTransaction, Zero, [true, false, false, true, true, false]),
            (RecipeKind::Shielded, AtLeastOne, [false, true, false, true, false, false]),
            (RecipeKind::Read, Zero, [false, false, false, false, true, true]),
            (RecipeKind::RemoteOutputs, Zero, [true, false, false, false, true, false]),
        ];

        for (kind, instructions, flags) in rows {
            let parts = kind.parts();
            let stated = [
                parts.url,
                parts.shielded,
                parts.builder_call,
                parts.builds_instructions,
                parts.own_inputs,
                parts.compute,
            ];

            assert_eq!((parts.instructions, stated), (instructions, flags), "{kind:?}");
        }
    }
}
