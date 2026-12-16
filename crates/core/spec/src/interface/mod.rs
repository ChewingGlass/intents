//! The interface: inputs, outputs, a display, and post conditions.
//!
//! [`InterfaceDoc`] is the spec of the stored form. `#[derive(Document)]` lays out the fixed part
//! from it, with the tables after it in field order and the pool last, and generates one accessor
//! for each table. A client hint is opaque at `publish`, which checks only that it lies inside the
//! document. `hints.rs` checks what the hints hold, off chain.

mod compat;
#[cfg(not(target_os = "solana"))]
mod hints;
mod intent_checks;
#[cfg(not(target_os = "solana"))]
mod keywords;
#[cfg(not(target_os = "solana"))]
mod rank;
mod sources;
mod validate;
mod view;
mod wire;
mod witnesses;

use bytemuck::{Pod, Zeroable};

use crate::layout::{Addresses, Inputs};
use crate::limits::{
    ADDRESSES, INPUTS, KEYWORDS, LITERALS, OUTPUTS, POST_CONDITIONS, READS, READ_INPUTS, TEMPLATE_BYTES,
};
use crate::{Address, Document, DocumentIdV1, LiteralV1, PostConditionV1, Table, Text};

pub use compat::{check_minor_successor, CompatError};
pub use intent_checks::IntentCheckV1;
#[cfg(not(target_os = "solana"))]
pub use keywords::{check_keywords, display_verb, KeywordError, MAX_KEYWORD_LEN};
#[cfg(not(target_os = "solana"))]
pub use rank::{bound_rank, rank_faults, RankFault, RankFinding, RankedInput};
#[cfg(not(target_os = "solana"))]
pub use sources::{InputSource, InputSourceKind};
pub use sources::{InputSourceV1, InterfaceReadV1, ReadInputV1};
pub use view::{AmountUnit, Interface};
pub(crate) use wire::INPUT_OPTIONAL;
pub use wire::{InputKindV1, InputV1, LandedOutputV1, OutputV1, Rank, INTERFACE_READ, OUTPUT_KIND, OUTPUT_OPTIONAL};
pub use witnesses::WitnessSourceV1;

/// An interface: the inputs, the outputs, the display, and the postconditions of an intent.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Document)]
#[document(kind = Interface, fixed = InterfaceDocV1, builder = InterfaceBuilder)]
pub struct InterfaceDoc {
    pub id: DocumentIdV1,
    #[text(max = TEMPLATE_BYTES)]
    pub name: Text,
    /// The template for people, such as `Send {i3} {i2} to {i1}`.
    #[text(max = TEMPLATE_BYTES)]
    pub display: Text,
    /// [`INTERFACE_READ`], or zero.
    pub flags: u8,
    #[table(max = INPUTS, marker = Inputs)]
    pub inputs: Table<InputV1>,
    #[table(max = OUTPUTS)]
    pub outputs: Table<OutputV1>,
    #[table(max = POST_CONDITIONS)]
    pub post_conditions: Table<PostConditionV1>,
    #[table(max = ADDRESSES, marker = Addresses)]
    pub addresses: Table<Address>,
    #[table(max = LITERALS)]
    pub literals: Table<LiteralV1>,
    /// Where a client takes an input's value from. `publish` reads only which inputs have one.
    #[table(max = INPUTS)]
    pub input_sources: Table<InputSourceV1>,

    /// The organization that owns the labels list that suggests input values, or zero.
    #[hint]
    pub suggestions_owner: Address,
    /// The name of the labels list. Its SHA-256 is a seed of the list's address.
    #[text(max = TEMPLATE_BYTES, hint)]
    pub suggestions_name: Text,
    /// The kind of the suggestions for each input or output that names one.
    #[table(max = INPUTS, hint)]
    pub input_kinds: Table<InputKindV1>,
    /// The values that the intent reports after it lands.
    #[table(max = OUTPUTS, hint)]
    pub landed_outputs: Table<LandedOutputV1>,
    #[table(max = READS, hint)]
    pub reads: Table<InterfaceReadV1>,
    /// The bound inputs of a read.
    #[table(max = READ_INPUTS, hint, owned_by = InterfaceReadV1::inputs)]
    pub read_inputs: Table<ReadInputV1>,
    #[table(max = KEYWORDS, hint)]
    pub keywords: Table<Text>,
    #[table(max = OUTPUTS, hint)]
    pub witness_sources: Table<WitnessSourceV1>,
    #[table(max = OUTPUTS, hint)]
    pub intent_checks: Table<IntentCheckV1>,
}

#[cfg(test)]
mod tests {
    use crate::layout::describe;
    use crate::wire::InterfaceDocV1;

    const SNAPSHOT: &str = include_str!("layout.txt");
    const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/interface/layout.txt");

    /// A change to the layout changes which documents parse, so the snapshot pins it.
    #[test]
    fn the_layout_matches_its_snapshot() {
        let layout = describe(InterfaceDocV1::LAYOUT);

        assert_eq!(layout, SNAPSHOT, "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`");
    }

    #[test]
    #[ignore = "writes the layout snapshot"]
    fn bless_the_layout_snapshot() {
        std::fs::write(SNAPSHOT_PATH, describe(InterfaceDocV1::LAYOUT)).unwrap();
    }
}
