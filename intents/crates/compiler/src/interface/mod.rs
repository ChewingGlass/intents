//! Compiles an interface: its inputs and outputs, its display, and its post conditions.

mod intent_checks;
mod read;
mod sources;
#[cfg(test)]
mod tests;
mod write;

use sdp_intents_spec::wire::{
    DocumentIdV1, InputKindV1, InputV1, IntentCheckV1, InterfaceSuggestionsV1, PostConditionV1, SemverV1, ValueRefV1,
};

use sdp_intents_spec::{BaseType, ValueType};

use crate::catalog::Catalog;
use crate::diagnostic::{Code, Diagnostic, Report};
use crate::envelope::{
    parse_json, SPEC, SPEC_1_1, SPEC_1_10, SPEC_1_11, SPEC_1_13, SPEC_1_14, SPEC_1_3, SPEC_1_4, SPEC_1_5, SPEC_1_8,
};
use crate::id::Id;
use crate::reader::{Node, Sink};
use crate::scope::{Field, Schema};
use crate::writer::{AddressTable, Pool};

/// An interface in binary form, with the schema that its implementations compile against.
#[derive(Clone, Debug)]
pub struct CompiledInterface {
    pub id: Id,
    pub version: SemverV1,
    pub document_id: DocumentIdV1,
    pub(crate) schema: Schema,
    pub bytes: Vec<u8>,
}

pub(crate) fn compile_interface(text: &str, catalog: &Catalog) -> Result<CompiledInterface, Report> {
    let value = parse_json(text)?;
    let mut build = Build::default();
    let compiled = build.interface(&value, catalog);

    build.sink.into_result(compiled)
}

/// An input as JSON states it. The mint of its amount display is resolved once every input and
/// output is known.
struct InputDraft<'v> {
    field: Field,
    name_node: Node<'v>,
    signer: bool,
    amount_unit: Option<UnitNode<'v>>,
    /// The kind of entry of the interface's suggestions that the input takes, such as `mint`.
    label_kind: Option<String>,
    source: Option<sources::SourceDraft<'v>>,
    /// `"affects": false`: the input changes nothing that the transaction moves or sets.
    no_effect: bool,
    rank: Option<sdp_intents_spec::Rank>,
    /// The input's type has a finding. The draft keeps its place, so later inputs keep their
    /// indexes, and references to it add no second finding.
    failed: bool,
}

/// An output as JSON states it. The mint of its amount display is resolved once every input and
/// output is known.
struct OutputDraft<'v> {
    field: Field,
    /// `"from"` and `"rentPayer"`: the read outputs that fill the output's witness.
    witness: Option<sources::WitnessDraft<'v>>,
    /// `"builds"` and `"rentPayer"`: what a read's `intent` output builds.
    check: Option<intent_checks::CheckDraft<'v>>,
    display: Option<AmountDisplay<'v>>,
    /// The kind of label that a client keeps for the output's address, such as `multisig`.
    label_kind: Option<String>,
}

struct AmountDisplay<'v> {
    /// Where the output's name is, for a finding about its type.
    name_pointer: String,
    unit: UnitNode<'v>,
}

/// What an `amount` display names: a `mint`, or a `u8` that holds the decimals.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UnitKind {
    Mint,
    Decimals,
}

struct UnitNode<'v> {
    kind: UnitKind,
    node: Node<'v>,
}

/// Stands in for the type of an input whose type has a finding. No document is written with it.
const PLACEHOLDER: ValueType = ValueType { base: BaseType::Bytes, array: false };

#[derive(Default)]
struct Build {
    sink: Sink,
    pool: Pool,
    addresses: AddressTable,
}

struct Suggestion {
    owner: [u8; 32],
    name: String,
}

struct SuggestionTables {
    kinds: Vec<InputKindV1>,
    suggestions: InterfaceSuggestionsV1,
}

struct Document<'d> {
    inputs: &'d [InputV1],
    outputs: &'d [Field],
    /// The mint of each output's `amount` display, or the default for none.
    output_mints: &'d [ValueRefV1],
    landed: &'d [Field],
    landed_mints: &'d [ValueRefV1],
    post_conditions: &'d [PostConditionV1],
    flags: u8,
    /// The owner and the name of the labels list that suggests input values.
    suggestions: Option<&'d Suggestion>,
    /// The kind of each input that names one, by the input's index, then of each output that names
    /// one, by its index with `OUTPUT_KIND` set.
    input_kinds: &'d [(u8, String)],
    sources: &'d sources::SourceTables,
    /// The document holds a field of spec 1.8.
    guarantees: bool,
    /// The document holds a field of spec 1.10.
    nested: bool,
    intent_checks: &'d [IntentCheckV1],
    keywords: &'d [String],
    /// The document holds a field of spec 1.14: a rank, or an amount display that names its mint by
    /// address.
    latest: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Parts {
    pub(crate) latest: bool,
    pub(crate) optional_outputs: bool,
    pub(crate) checked: bool,
    pub(crate) nested: bool,
    pub(crate) guarantees: bool,
    pub(crate) displays_outputs: bool,
    pub(crate) lands: bool,
    pub(crate) suggests: bool,
    pub(crate) sources: bool,
}

impl Parts {
    /// An interface with a rank, or with an amount display that names its mint by address, states
    /// spec 1.14. An interface with an optional output states spec 1.13. A read whose `intent` output states
    /// what it builds states spec 1.11. An interface with a
    /// witness source or a read's `intent` output states spec 1.10. One with a
    /// postcondition and no message, or an output kind, states spec 1.8. One with
    /// input sources states spec 1.5, one with suggestions spec 1.4, and one with landed outputs spec
    /// 1.3, which add them. One with an output display states spec 1.1, which adds the extension, and
    /// every other interface states 1.0.
    pub(crate) fn spec(self) -> &'static str {
        match self {
            Parts { latest: true, .. } => SPEC_1_14,
            Parts { optional_outputs: true, .. } => SPEC_1_13,
            Parts { checked: true, .. } => SPEC_1_11,
            Parts { nested: true, .. } => SPEC_1_10,
            Parts { guarantees: true, .. } => SPEC_1_8,
            Parts { sources: true, .. } => SPEC_1_5,
            Parts { suggests: true, .. } => SPEC_1_4,
            Parts { lands: true, .. } => SPEC_1_3,
            Parts { displays_outputs: true, .. } => SPEC_1_1,
            _ => SPEC,
        }
    }
}

/// Adds a finding for each name that an earlier entry already uses.
pub fn check_unique<'n, 'v: 'n>(names: impl Iterator<Item = (&'n str, &'n Node<'v>)>, sink: &mut Sink) {
    let mut seen: Vec<&str> = Vec::new();

    names.for_each(|(name, node)| {
        if seen.contains(&name) {
            sink.push(Diagnostic::new(
                Code::DuplicateName,
                &node.pointer,
                format!("the name `{name}` is already used"),
            ));
        }

        seen.push(name);
    });
}
