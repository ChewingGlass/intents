//! Compiles an interface: its inputs and outputs, its display, and its post conditions.

mod intent_checks;
mod read;
mod sources;
#[cfg(test)]
mod tests;
mod write;

pub(crate) use read::read_label_kind;

use intents_spec::wire::{DocumentIdV1, InputKindV1, InputV1, IntentCheckV1, PostConditionV1, SemverV1};

use intents_spec::{BaseType, ValueType};

use crate::catalog::Catalog;
use crate::diagnostic::{Code, Diagnostic, Report};
use crate::envelope::parse_json;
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
    rank: Option<intents_spec::Rank>,
    /// The input's type has a finding. The draft keeps its place, so later inputs keep their
    /// indexes, and references to it add no second finding.
    failed: bool,
}

/// An output as JSON states it. The mint of its amount display is resolved once every input and
/// output is known.
struct OutputDraft<'v> {
    field: Field,
    /// `"from"`: the read output that fills the output's witness.
    witness: Option<Node<'v>>,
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

/// The input kinds and the labels list, with their texts in the pool.
struct SuggestionTables {
    kinds: Vec<InputKindV1>,
    owner: intents_spec::Address,
    name: intents_spec::Text,
}

struct Document<'d> {
    inputs: &'d [InputV1],
    outputs: &'d [Field],
    /// The mint of each output's `amount` display, or the default for none.
    output_mints: &'d [intents_spec::wire::Display],
    landed: &'d [Field],
    landed_mints: &'d [intents_spec::wire::Display],
    post_conditions: &'d [PostConditionV1],
    flags: intents_spec::wire::InterfaceFlags,
    /// The owner and the name of the labels list that suggests input values.
    suggestions: Option<&'d Suggestion>,
    /// The kind of each input that names one, by the input's index, then of each output that names
    /// one, by its index with `OUTPUT_KIND` set.
    input_kinds: &'d [(u8, String)],
    sources: &'d sources::SourceTables,
    intent_checks: &'d [IntentCheckV1],
    keywords: &'d [String],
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
