//! The interface: inputs, outputs, a display, and post conditions.
//!
//! [`InterfaceDoc`] is the spec of the stored form. `#[document]` lays out the fixed part
//! from it, with the tables after it in field order and the pool last, and generates one accessor
//! for each table. A client hint is opaque at `publish`, which checks only that it lies inside the
//! document. `hints.rs` checks what the hints hold, off chain. `held` marks the table that
//! the view finds when it reads the document. `owned_by` marks a table whose runs the entries of
//! another table name by a range.

mod compat;
mod entries;
#[cfg(not(target_os = "solana"))]
mod hints;
#[cfg(not(target_os = "solana"))]
mod keywords;
#[cfg(not(target_os = "solana"))]
mod layout;
mod output_intents;
#[cfg(not(target_os = "solana"))]
mod rank;
mod sources;
mod validate;
mod view;

use crate::limits::{
    ADDRESSES, INPUTS, KEYWORDS, LITERALS, MAX_DOCUMENT_NAME, OUTPUTS, POST_CONDITIONS, READS, READ_INPUTS,
    TEMPLATE_BYTES,
};
use crate::wire::{DocumentHeaderV1, DocumentIdV1, Reserved};
use crate::{document, Address, LiteralV1, PostConditionV1, Table, Text};

pub use compat::{check_minor_successor, CompatError};
#[cfg(not(target_os = "solana"))]
pub use entries::InputMode;
pub use entries::{
    Display, InputFlags, InputKindV1, InputOrOutput, InputV1, InterfaceFlags, MeasuredOutputV1, OutputFlags, OutputV1,
    Rank,
};
#[cfg(not(target_os = "solana"))]
pub use keywords::{check_keywords, display_verb, KeywordError, MAX_KEYWORD_LEN};
#[cfg(not(target_os = "solana"))]
pub use layout::{InputLayout, InterfaceLayout};
pub use output_intents::OutputIntentSourceV1;
#[cfg(not(target_os = "solana"))]
pub use rank::{bound_rank, rank_faults, RankFault, RankFinding, RankedInput};
pub use sources::{InputSource, InterfaceReadV1, ReadInputV1, SourcedInputV1};
pub use view::{AmountUnit, Declared, Interface};

/// An interface: the inputs, the outputs, the display, and the postconditions of an intent. This
/// struct is the fixed part as it is stored. `layout.txt` beside it lists each field's offset and
/// size, and a test keeps the two equal.
#[document(kind = Interface)]
pub struct InterfaceDoc {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    /// The name of the interface, such as `token.transfer`. The id holds only its hash.
    #[text(max = MAX_DOCUMENT_NAME)]
    pub name: Text,
    /// A template, such as `Send {i3} {i2} to {i1}`.
    #[text(max = TEMPLATE_BYTES)]
    pub display: Text,
    pub flags: InterfaceFlags,
    /// The inputs of the interface. An intent holds one value for each, in this order, before the
    /// inputs of the implementation.
    #[table(max = INPUTS, held)]
    pub inputs: Table<InputV1>,
    /// The values that a recipe gives before the transaction runs: the address of a bound account, a
    /// value that a builder returns, or the value that a read computes.
    #[table(max = OUTPUTS)]
    pub outputs: Table<OutputV1>,
    /// The postconditions that every implementation keeps. `verify` checks each one in the simulation.
    #[table(max = POST_CONDITIONS)]
    pub post_conditions: Table<PostConditionV1>,
    /// The addresses that `ValueRef::Address` names, such as the mint of an `amount` display.
    #[table(max = ADDRESSES)]
    pub addresses: Table<Address>,
    /// The literals that `ValueRef::Literal` names.
    #[table(max = LITERALS)]
    pub literals: Table<LiteralV1>,
    /// Where a client takes the value of an input from: a read's output, a default, or a fresh key
    /// (`DESIGN.md`, 4.21). `publish` reads only which inputs have a source.
    #[table(max = INPUTS)]
    pub input_sources: Table<SourcedInputV1>,

    /// The owner of the labels list that suggests input values, or zero for none.
    #[hint]
    pub suggestions_owner: Address,
    /// Its SHA-256 is a seed of the labels list's address.
    #[text(max = TEMPLATE_BYTES, hint)]
    pub suggestions_name: Text,
    /// The label kind of each input or output that has one, such as `vault`. The suggestions list holds
    /// entries of these kinds (`DESIGN.md`, 4.21).
    #[table(max = INPUTS, hint)]
    pub input_kinds: Table<InputKindV1>,
    /// The values that the registry or a client measures after the transaction of an intent lands.
    /// The `implementation_measured_outputs` table of an implementation says how to measure each one.
    #[table(max = OUTPUTS)]
    pub measured_outputs: Table<MeasuredOutputV1>,
    /// The read interfaces that a client runs before it plans, to fill inputs (`DESIGN.md`, 4.21).
    #[table(max = READS, hint)]
    pub reads: Table<InterfaceReadV1>,
    /// The inputs of every read. The `inputs` range of a read names its run.
    #[table(max = READ_INPUTS, hint, owned_by = InterfaceReadV1::inputs)]
    pub read_inputs: Table<ReadInputV1>,
    /// Words that find the interface on a client's command line besides its verb, such as `earn`.
    /// Nobody signs them.
    #[table(max = KEYWORDS, hint)]
    pub keywords: Table<Text>,
    /// The read output that holds the stored `execute` of each `intent` output (`DESIGN.md`, 4.21).
    #[table(max = OUTPUTS, hint)]
    pub output_intent_sources: Table<OutputIntentSourceV1>,
    pub reserved: Reserved<8>,
}

#[cfg(test)]
mod tests {
    use super::InterfaceDoc;
    use crate::wire::describe;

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
