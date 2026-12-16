//! The interface: inputs, outputs, a display, and post conditions.
//!
//! [`InterfaceDoc`] is the spec of the stored form. `#[document]` lays out the fixed part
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

use crate::layout::Reserved;
use crate::limits::{
    ADDRESSES, INPUTS, KEYWORDS, LITERALS, OUTPUTS, POST_CONDITIONS, READS, READ_INPUTS, TEMPLATE_BYTES,
};
use crate::{document, Address, DocumentHeaderV1, DocumentIdV1, LiteralV1, PoolRefV1, PostConditionV1, Table, Text};

pub use compat::{check_minor_successor, CompatError};
pub use intent_checks::IntentCheckV1;
#[cfg(not(target_os = "solana"))]
pub use keywords::{check_keywords, display_verb, KeywordError, MAX_KEYWORD_LEN};
#[cfg(not(target_os = "solana"))]
pub use rank::{bound_rank, rank_faults, RankFault, RankFinding, RankedInput};
#[cfg(not(target_os = "solana"))]
pub use sources::InputSource;
pub use sources::{InputSourceV1, InterfaceReadV1, ReadInputV1, SourcedInputV1};
pub use view::{AmountUnit, Interface};
pub use wire::{
    Display, DisplayV1, InputFlags, InputKindV1, InputV1, InterfaceFlags, LandedOutputV1, OutputFlags, OutputV1, Rank,
    OUTPUT_KIND,
};
pub use witnesses::WitnessSourceV1;

/// An interface: the inputs, the outputs, the display, and the postconditions of an intent. This
/// struct is the fixed part as it is stored. `layout.txt` beside it lists each field's offset and
/// size, and a test keeps the two equal.
#[document(kind = Interface)]
pub struct InterfaceDoc {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    #[text(max = TEMPLATE_BYTES)]
    pub name: Text,
    /// A template, such as `Send {i3} {i2} to {i1}`.
    #[text(max = TEMPLATE_BYTES)]
    pub display: Text,
    pub flags: InterfaceFlags,
    #[table(max = INPUTS)]
    pub inputs: Table<InputV1>,
    #[table(max = OUTPUTS)]
    pub outputs: Table<OutputV1>,
    #[table(max = POST_CONDITIONS)]
    pub post_conditions: Table<PostConditionV1>,
    #[table(max = ADDRESSES)]
    pub addresses: Table<Address>,
    #[table(max = LITERALS)]
    pub literals: Table<LiteralV1>,
    /// `publish` reads only which inputs have a source.
    #[table(max = INPUTS)]
    pub input_sources: Table<SourcedInputV1>,

    /// The owner of the labels list that suggests input values, or zero for none.
    #[hint]
    pub suggestions_owner: Address,
    /// Its SHA-256 is a seed of the labels list's address.
    #[text(max = TEMPLATE_BYTES, hint)]
    pub suggestions_name: Text,
    #[table(max = INPUTS, hint)]
    pub input_kinds: Table<InputKindV1>,
    #[table(max = OUTPUTS, hint)]
    pub landed_outputs: Table<LandedOutputV1>,
    #[table(max = READS, hint)]
    pub reads: Table<InterfaceReadV1>,
    #[table(max = READ_INPUTS, hint, owned_by = InterfaceReadV1::inputs)]
    pub read_inputs: Table<ReadInputV1>,
    #[table(max = KEYWORDS, hint)]
    pub keywords: Table<Text>,
    #[table(max = OUTPUTS, hint)]
    pub witness_sources: Table<WitnessSourceV1>,
    #[table(max = OUTPUTS, hint)]
    pub intent_checks: Table<IntentCheckV1>,
    pub pool: PoolRefV1,
    pub reserved: Reserved<8>,
}

#[cfg(test)]
mod tests {
    use super::InterfaceDoc;
    use crate::layout::describe;

    const SNAPSHOT: &str = include_str!("layout.txt");
    const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/interface/layout.txt");

    /// A change to the layout changes which documents parse, so the snapshot pins it.
    #[test]
    fn the_layout_matches_its_snapshot() {
        let layout = describe(InterfaceDoc::LAYOUT);

        assert_eq!(layout, SNAPSHOT, "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`");
    }

    #[test]
    #[ignore = "writes the layout snapshot"]
    fn bless_the_layout_snapshot() {
        std::fs::write(SNAPSHOT_PATH, describe(InterfaceDoc::LAYOUT)).unwrap();
    }
}
