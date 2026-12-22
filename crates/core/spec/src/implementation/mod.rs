//! The implementation. [`ImplementationDoc`] is the spec of the stored form. `#[document]` lays out
//! the fixed part from it, with the tables after it in field order and the pool last, and
//! generates one accessor for each table. `wire` and the files beside it hold the entry types.

mod account;
mod applies;
mod applies_messages;
mod compute;
mod declarations;
mod document_ref;
mod entries;
#[cfg(not(target_os = "solana"))]
mod hints;
mod inputs;
mod landed;
mod names;
mod read_bindings;
mod segment;
mod shielded;
mod stated_signers;
mod stored_message;
mod validate;
mod view;

pub use account::AddressSource;
pub use applies::{Applies, AppliesKind, AppliesV1, CheckedInputs, Discriminator, MAX_DISCRIMINATOR_BYTES};
#[cfg(not(target_os = "solana"))]
pub use compute::{BinaryNode, BinaryOp};
pub use compute::{ComputeNode, ComputeNodeV1};
pub use declarations::{
    key_fits_after_tag, kind_name_fits, AccountKindV1, AccountPosition, AuthorityV1, FunderSlotV1, KEY_BYTES,
    MAX_KIND_NAME_BYTES, MAX_MATCH_BYTES, MAX_TAG_BYTES,
};
pub use document_ref::DocumentRefV1;
pub use entries::{AccountFlags, AccountV1, Encoding, InstructionV1, OutputBindingV1, RecipeKind, Runs, SegmentV1};
pub use inputs::ImplementationInputKindV1;
pub use landed::{EventFieldV1, EventType, EventTypeV1, EventV1, LandedSource, LandedV1, PATH_SEPARATOR};
#[cfg(not(target_os = "solana"))]
pub use landed::{EventLayout, LocatedField};
pub use names::{NameAddress, NameV1};
pub use read_bindings::ReadBindingV1;
pub use segment::Segment;
pub use shielded::{ShieldedEntry, ShieldedProtocol, ShieldedV1};
pub use stated_signers::{StatedSigners, StatedSignersV1};
pub use stored_message::{StoredMessage, StoredMessageV1};
pub use view::Implementation;

use crate::limits::{
    ACCOUNTS, ACCOUNT_KINDS, ADDRESSES, APPLIES, AUTHORITIES, COMPUTE_NODES, EVENTS, EVENT_FIELDS, EVENT_TYPES,
    FUNDER_SLOTS, IMPLEMENTATION_INPUTS, INSTRUCTIONS, INSTRUCTION_ACCOUNTS, LITERALS, NAMES, OUTPUTS, POST_CONDITIONS,
    READS, READ_INPUTS, SEEDS, SEGMENTS, TEMPLATE_BYTES,
};
use crate::wire::{Accounts, Checked, ComputeNodes, DocumentHeaderV1, DocumentIdV1, Index, Reserved};
use crate::{document, Address, InputV1, LiteralV1, PostConditionV1, ReadInputV1, Table, Text};
pub use inputs::ImplementationSourcedInputV1;

/// An implementation: how a recipe builds the intent of an interface, and what it checks. This
/// struct is the fixed part as it is stored. `layout.txt` beside it lists each field's offset and
/// size, and a test keeps the two equal. A table of a part that the recipe does not use is empty.
/// An implementation table whose name an interface table also has takes the `implementation_`
/// prefix, so the two tables have different markers.
#[document(kind = Implementation)]
pub struct ImplementationDoc {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    /// The interface and the lowest version of it that this implementation implements.
    pub implements: DocumentIdV1,
    /// The genesis hash of the cluster whose programs the implementation names.
    pub cluster: Address,
    pub recipe_kind: Checked<RecipeKind, 1>,
    #[text(max = TEMPLATE_BYTES)]
    pub name: Text,
    #[text(max = TEMPLATE_BYTES)]
    pub message: Text,
    /// Empty unless the recipe is remote.
    #[text(max = TEMPLATE_BYTES)]
    pub url: Text,
    #[table(max = APPLIES)]
    pub applies_checks: Table<AppliesV1>,
    /// The message that a client shows when an `applies_checks` check fails, one for each check.
    #[table(max = APPLIES, hint)]
    pub applies_messages: Table<Text>,
    #[table(max = POST_CONDITIONS)]
    pub implementation_post_conditions: Table<PostConditionV1>,
    #[table(max = ADDRESSES)]
    pub implementation_addresses: Table<Address>,
    #[table(max = ACCOUNTS)]
    pub accounts: Table<AccountV1>,
    /// The seeds of every PDA, as each `AddressSource::Pda` and the stated signers name a run.
    #[table(max = SEEDS)]
    pub seeds: Table<SegmentV1>,
    #[table(max = INSTRUCTIONS)]
    pub instructions: Table<InstructionV1>,
    #[table(max = INSTRUCTION_ACCOUNTS, owned_by = InstructionV1::accounts)]
    pub instruction_accounts: Table<Index<Accounts>>,
    #[table(max = SEGMENTS, owned_by(InstructionV1::segments = instruction_segments))]
    pub segments: Table<SegmentV1>,
    #[table(max = OUTPUTS)]
    pub output_bindings: Table<OutputBindingV1>,
    #[table(max = LITERALS)]
    pub implementation_literals: Table<LiteralV1>,
    #[table(max = NAMES)]
    pub names: Table<NameV1>,
    #[table(max = EVENTS, hint)]
    pub events: Table<EventV1>,
    #[table(max = EVENT_FIELDS, hint, owned_by = EventV1::fields)]
    pub event_fields: Table<EventFieldV1>,
    #[table(max = EVENT_TYPES, hint)]
    pub event_types: Table<EventTypeV1>,
    #[table(max = OUTPUTS, hint)]
    pub landed: Table<LandedV1>,
    #[table(max = COMPUTE_NODES, hint)]
    pub compute_nodes: Table<ComputeNodeV1>,
    /// One node index for each output of the interface, in order. Empty unless the recipe is a read.
    #[table(max = OUTPUTS)]
    pub computed_outputs: Table<Index<ComputeNodes>>,
    #[table(max = READS, hint)]
    pub read_bindings: Table<ReadBindingV1>,
    #[table(max = FUNDER_SLOTS)]
    pub funder_slots: Table<FunderSlotV1>,
    #[table(max = ACCOUNT_KINDS)]
    pub account_kinds: Table<AccountKindV1>,
    #[table(max = AUTHORITIES, owned_by(AccountKindV1::authorities = kind_authorities))]
    pub authorities: Table<AuthorityV1>,
    pub stated_signers: StatedSignersV1,
    /// The inputs that the implementation declares. An intent holds them after the interface's.
    #[table(max = IMPLEMENTATION_INPUTS)]
    pub implementation_inputs: Table<InputV1>,
    #[table(max = IMPLEMENTATION_INPUTS, hint)]
    pub implementation_input_kinds: Table<ImplementationInputKindV1>,
    #[table(max = IMPLEMENTATION_INPUTS, hint)]
    pub implementation_input_sources: Table<ImplementationSourcedInputV1>,
    #[table(max = READ_INPUTS, hint, owned_by(ReadBindingV1::inputs = read_inputs))]
    pub implementation_read_inputs: Table<ReadInputV1>,
    pub shielded: ShieldedV1,
    pub stored_message: StoredMessageV1,
    pub runs: Checked<Runs, 1>,
    pub reserved: Reserved<7>,
}

#[cfg(test)]
mod tests {
    use super::ImplementationDoc;
    use crate::wire::describe;

    const SNAPSHOT: &str = include_str!("layout.txt");
    const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/implementation/layout.txt");

    /// A change to the layout changes which documents parse, so the snapshot pins it.
    #[test]
    fn the_layout_matches_its_snapshot() {
        let layout = describe(ImplementationDoc::LAYOUT);

        assert_eq!(layout, SNAPSHOT, "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`");
    }

    #[test]
    #[ignore = "writes the layout snapshot"]
    fn bless_the_layout_snapshot() {
        std::fs::write(SNAPSHOT_PATH, describe(ImplementationDoc::LAYOUT)).unwrap();
    }
}
