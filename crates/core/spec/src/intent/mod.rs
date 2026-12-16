//! The intent: the interface and implementation versions, the options, and one value for each input
//! of the interface and of the implementation. [`IntentDoc`] is the spec of the stored form.
//! `begin_intent` takes these bytes as its instruction data.

mod view;
mod wire;

use crate::layout::Reserved;
use crate::limits::INTENT_INPUTS;
use crate::{document, DocumentHeaderV1, DocumentIdV1, PoolRefV1, Table, Text};

pub use view::Intent;
pub use wire::{IntentFlags, IntentOptions};

/// An intent. This struct is the fixed part as it is stored. `layout.txt` beside it lists each
/// field's offset and size, and a test keeps the two equal.
#[document(kind = Intent)]
pub struct IntentDoc {
    pub header: DocumentHeaderV1,
    /// Exact versions. The service pins the ranges of the JSON intent at `prepare`.
    pub interface: DocumentIdV1,
    pub implementation: DocumentIdV1,
    pub flags: IntentFlags,
    /// One `Text` for each input of the interface and then of the implementation. Each range holds
    /// the input in borsh, so an optional input starts with its tag.
    #[table(max = INTENT_INPUTS)]
    pub intent_inputs: Table<Text>,
    pub pool: PoolRefV1,
    pub reserved: Reserved<8>,
}

#[cfg(test)]
mod tests {
    use super::IntentDoc;
    use crate::layout::{describe, Builder, Overflow};
    use crate::{DocumentIdV1, IntentFlags, Text};

    const SNAPSHOT: &str = include_str!("layout.txt");
    const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/intent/layout.txt");

    /// A change to the layout changes which intents parse, so the snapshot pins it.
    #[test]
    fn the_layout_matches_its_snapshot() {
        let layout = describe(IntentDoc::LAYOUT);

        assert_eq!(layout, SNAPSHOT, "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`");
    }

    #[test]
    fn a_count_that_does_not_fit_fails_the_build() {
        let builder = Builder::<IntentDoc> {
            interface: DocumentIdV1::default(),
            implementation: DocumentIdV1::default(),
            flags: IntentFlags::empty(),
            intent_inputs: &[Text::default(); 256],
            pool: &[],
        };

        assert_eq!(builder.build(), Err(Overflow("the count of the intent inputs table")));
    }

    #[test]
    #[ignore = "writes the layout snapshot"]
    fn bless_the_layout_snapshot() {
        std::fs::write(SNAPSHOT_PATH, describe(IntentDoc::LAYOUT)).unwrap();
    }
}
