use sdp_intents_spec::wire::{
    InputV1, PoolRefV1, PostConditionV1, ValueRefV1, INTERFACE_READ, INTERFACE_SETTLES_LATER, OUTPUT_KIND,
};
use sdp_intents_spec::{Address, BaseType, Rank, ValueSource, ValueType};
use serde_json::Value;

use crate::catalog::Catalog;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::Shape;
use crate::envelope::{check_stated_spec, read_envelope, reported, root, states_messages};
use crate::id::Id;
use crate::limits;
use crate::post_condition::{read_post_condition, Allows, Output};
use crate::reader::{Node, Object, Sink};
use crate::reference::{parse_value, ValueText};
use crate::scope::{Allowed, Field, Names, Resolved, Schema};
use crate::template::compile_template;
use crate::value_type::read_value_type;
use sdp_intents_spec::Placeholder;

use super::{
    check_unique, AmountDisplay, Build, CompiledInterface, Document, InputDraft, OutputDraft, Parts, Suggestion,
    UnitKind, UnitNode, PLACEHOLDER,
};

fn label_kinds(drafts: &[InputDraft<'_>], output_drafts: &[OutputDraft<'_>]) -> Vec<(u8, String)> {
    let output_kinds = output_drafts
        .iter()
        .zip(0u8..)
        .filter_map(|(draft, index)| Some((index | OUTPUT_KIND, draft.label_kind.clone()?)));

    drafts
        .iter()
        .zip(0u8..)
        .filter_map(|(draft, index)| Some((index, draft.label_kind.clone()?)))
        .chain(output_kinds)
        .collect()
}

impl Build {
    pub(super) fn interface(&mut self, value: &Value, catalog: &Catalog) -> Option<CompiledInterface> {
        let mut object = root(value, &mut self.sink)?;
        let envelope = read_envelope(&mut object, "interface", catalog, &mut self.sink);

        let read = object.field("read").and_then(|read| read.bool(&mut self.sink)).unwrap_or(false);
        // The UX lint reads `examples` and `unranked` (`crate::ux`). No document holds them.
        object.field("examples");
        object.field("unranked");
        let drafts = self.inputs(&mut object);
        let output_drafts: Vec<OutputDraft<'_>> =
            self.outputs(&mut object, "outputs").into_iter().map(|draft| read_output_type(draft, read)).collect();
        let landed_drafts = self.outputs(&mut object, "landedOutputs");
        let outputs: Vec<Field> = output_drafts.iter().map(|draft| draft.field.clone()).collect();
        let landed: Vec<Field> = landed_drafts.iter().map(|draft| draft.field.clone()).collect();
        let suggestions = object.field("suggestions").and_then(|node| self.suggestions(&node, catalog));
        let reads = object.field("reads");
        let inputs = drafts.iter().map(|draft| draft.field.clone()).collect();
        let schema = Schema { inputs, own_inputs: Vec::new(), outputs, landed, read };
        let failed: Vec<String> =
            drafts.iter().filter(|draft| draft.failed).map(|draft| draft.field.name.clone()).collect();
        let names = Names {
            failed: &failed,
            ..Names::new(&schema, &[], Allowed { payers: false, accounts: false, builder: false })
        };

        let display = object
            .required("display", &mut self.sink)
            .and_then(|display| compile_template(&display, &names, &mut self.sink));
        let inputs: Vec<InputV1> = drafts.iter().map(|draft| self.encode_input(draft, &names)).collect();
        let sources = self.sources(reads, &drafts, &output_drafts, &names, catalog);
        let intent_checks = self.intent_checks(&output_drafts, read);
        let output_mints = self.amount_mints(&output_drafts, &names);
        let landed_mints = self.amount_mints(&landed_drafts, &names);
        self.check_landed_units(&landed_drafts);
        let post_conditions = self.post_conditions(&mut object, &names, states_messages(envelope.as_ref()));
        let keywords = self.keywords(&mut object, display.as_deref());
        let flags = self.settlement(&mut object) | if read { INTERFACE_READ } else { 0 };

        let pointer = object.pointer().to_owned();

        self.check_read(&pointer, &drafts, &schema, flags, post_conditions.len());
        self.check_landed(&pointer, &schema);
        object.finish(&mut self.sink);
        self.check_schema(&pointer, &schema, &inputs, &post_conditions);

        self.check_landed_kinds(&landed_drafts);
        self.check_ranks(&drafts);
        let input_kinds = label_kinds(&drafts, &output_drafts);
        let literal_mint = |mint: &ValueRefV1| mint.source == u8::from(ValueSource::Address);
        let latest =
            inputs.iter().any(|input| literal_mint(&input.amount_mint) || input.rank().ok().flatten().is_some())
                || output_mints.iter().chain(&landed_mints).any(literal_mint);

        let guarantees = post_conditions.iter().any(|condition| condition.message == PoolRefV1::default())
            || input_kinds.iter().any(|(entry, _)| entry & OUTPUT_KIND != 0)
            || !keywords.is_empty();
        let nested = !sources.witness_sources.is_empty()
            || schema.outputs.iter().any(|output| output.shape.value_type.base == BaseType::StatedIntent);
        let document = Document {
            inputs: &inputs,
            outputs: &schema.outputs,
            output_mints: &output_mints,
            landed: &schema.landed,
            landed_mints: &landed_mints,
            post_conditions: &post_conditions,
            flags,
            suggestions: suggestions.as_ref(),
            input_kinds: &input_kinds,
            sources: &sources,
            guarantees: guarantees || nested,
            nested,
            intent_checks: &intent_checks,
            keywords: &keywords,
            latest,
        };

        let bytes = self.finish(envelope.as_ref(), display.as_deref(), &drafts, document, &pointer)?;
        let envelope = envelope?;

        Some(CompiledInterface {
            id: envelope.id,
            version: envelope.version,
            document_id: envelope.document_id,
            schema,
            bytes,
        })
    }

    fn finish(
        &mut self,
        envelope: Option<&crate::envelope::Envelope>,
        display: Option<&[u8]>,
        drafts: &[InputDraft<'_>],
        document: Document<'_>,
        pointer: &str,
    ) -> Option<Vec<u8>> {
        let parts = Parts {
            latest: document.latest,
            optional_outputs: document.outputs.iter().any(|output| output.shape.optional),
            checked: !document.intent_checks.is_empty(),
            nested: document.nested,
            guarantees: document.guarantees,
            displays_outputs: document.output_mints.iter().any(|mint| *mint != ValueRefV1::default()),
            lands: !document.landed.is_empty(),
            suggests: document.suggestions.is_some() || !document.input_kinds.is_empty(),
            sources: !document.sources.is_empty() || document.inputs.iter().any(|input| !input.affects()),
        };
        check_stated_spec(envelope, parts.spec(), "interface", pointer, &mut self.sink);

        let envelope = envelope?;
        let display = display?;
        self.check_display_coverage(drafts, display);

        if !self.sink.is_empty() {
            return None;
        }

        self.write(envelope, display, document)
    }

    pub(super) fn check_schema(
        &mut self,
        pointer: &str,
        schema: &Schema,
        inputs: &[InputV1],
        post_conditions: &[PostConditionV1],
    ) {
        limits::check(&mut self.sink, pointer, "inputs", inputs.len(), limits::INPUTS);
        limits::check(&mut self.sink, pointer, "outputs", schema.outputs.len(), limits::OUTPUTS);
        limits::check(&mut self.sink, pointer, "post conditions", post_conditions.len(), limits::POST_CONDITIONS);

        limits::check(&mut self.sink, pointer, "landed outputs", schema.landed.len(), limits::OUTPUTS);
    }

    /// `"chewing.glass/tokens"`: the organization that owns the list, and its name.
    pub(super) fn suggestions(&mut self, node: &Node<'_>, catalog: &Catalog) -> Option<Suggestion> {
        let id = reported(Id::parse(node.str(&mut self.sink)?), node, &mut self.sink)?;
        let Some(owner) = catalog.publisher(&id.organization) else {
            self.sink.push(Diagnostic::new(
                Code::UnknownPublisher,
                &node.pointer,
                format!("the organization `{}` has no address", id.organization),
            ));
            return None;
        };

        Some(Suggestion { owner: owner.0, name: id.name })
    }

    pub(super) fn inputs<'v>(&mut self, object: &mut Object<'v>) -> Vec<InputDraft<'v>> {
        let nodes = object.required("inputs", &mut self.sink).and_then(|inputs| inputs.array(&mut self.sink));
        let drafts: Vec<InputDraft<'v>> =
            nodes.unwrap_or_default().iter().filter_map(|input| read_input(input, &mut self.sink)).collect();

        check_unique(drafts.iter().map(|draft| (draft.field.name.as_str(), &draft.name_node)), &mut self.sink);
        drafts
    }

    /// `outputs` or `landedOutputs`, which share one form.
    pub(super) fn outputs<'v>(&mut self, object: &mut Object<'v>, key: &str) -> Vec<OutputDraft<'v>> {
        let nodes = object.field(key).and_then(|outputs| outputs.array(&mut self.sink)).unwrap_or_default();
        let outputs: Vec<OutputDraft<'v>> =
            nodes.iter().filter_map(|output| read_output(output, &mut self.sink)).collect();

        check_unique(outputs.iter().map(|output| output.field.name.as_str()).zip(nodes.iter()), &mut self.sink);
        outputs
    }

    /// The mint of each draft's `amount` display, or the default for none.
    pub(super) fn amount_mints(&mut self, drafts: &[OutputDraft<'_>], names: &Names<'_>) -> Vec<ValueRefV1> {
        drafts
            .iter()
            .map(|draft| {
                let Some(display) = &draft.display else { return ValueRefV1::default() };
                let value_type = draft.field.shape.value_type;
                let resolved = self.resolve_amount_mint(value_type, &display.name_pointer, &display.unit, names);

                resolved.unwrap_or_default()
            })
            .collect()
    }

    /// `"keywords"`: words that find the interface besides its verb, such as `earn`.
    fn keywords(&mut self, object: &mut Object<'_>, display: Option<&[u8]>) -> Vec<String> {
        let Some(node) = object.field("keywords") else { return Vec::new() };
        let Some(nodes) = node.array(&mut self.sink) else { return Vec::new() };
        let keywords: Vec<String> =
            nodes.iter().filter_map(|keyword| keyword.str(&mut self.sink).map(str::to_owned)).collect();
        let checked =
            sdp_intents_spec::check_keywords(keywords.iter().map(String::as_bytes), display.unwrap_or_default());

        if let Err(error) = checked {
            self.sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, error.to_string())
                    .help("list at most 8 distinct words of 1 to 24 lowercase letters or spaces, other than the verb"),
            );
        }

        keywords
    }

    /// A landed output is a value, not an account that a client keeps, so it names no label kind.
    fn check_landed_kinds(&mut self, drafts: &[OutputDraft<'_>]) {
        if drafts.iter().any(|draft| draft.label_kind.is_some()) {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                "/landedOutputs",
                "a landed output names no `labelKind`",
            ));
        }
    }

    /// The planner reads a landed output's decimals from the chain, so its display names a mint.
    fn check_landed_units(&mut self, drafts: &[OutputDraft<'_>]) {
        let decimals = drafts
            .iter()
            .filter_map(|draft| draft.display.as_ref())
            .filter(|display| display.unit.kind == UnitKind::Decimals);

        for display in decimals {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &display.unit.node.pointer,
                "the amount display of a landed output names a `mint`",
            ));
        }
    }

    /// A landed output is a scalar of fixed size that a read never reports, and its name differs from
    /// every output's, so a reference names one value.
    pub(super) fn check_landed(&mut self, pointer: &str, schema: &Schema) {
        let shared = schema.landed.iter().find(|landed| schema.outputs.iter().any(|output| output.name == landed.name));
        let unfixed = schema.landed.iter().find(|landed| landed.shape.value_type.fixed_len().is_none());
        let findings = [
            (schema.read && !schema.landed.is_empty(), "a read interface lands nothing".to_owned()),
            (shared.is_some(), format!("`{}` is an output and a landed output", shared.map_or("", |field| &field.name))),
            (
                unfixed.is_some(),
                format!(
                    "the landed output `{}` has no fixed size. A landed output is an integer, a bool, an address, or a mint",
                    unfixed.map_or("", |field| &field.name)
                ),
            ),
        ];

        findings.into_iter().filter(|(fails, _)| *fails).for_each(|(_, message)| {
            self.sink.push(Diagnostic::new(Code::InvalidValue, &format!("{pointer}/landedOutputs"), message));
        });
    }

    pub(super) fn post_conditions(
        &mut self,
        object: &mut Object<'_>,
        names: &Names<'_>,
        message: bool,
    ) -> Vec<PostConditionV1> {
        let nodes =
            object.field("postConditions").and_then(|conditions| conditions.array(&mut self.sink)).unwrap_or_default();

        nodes
            .iter()
            .filter_map(|condition| {
                let output = Output { pool: &mut self.pool, addresses: &mut self.addresses };

                read_post_condition(condition, names, Allows { invokes_only: false, message }, output, &mut self.sink)
            })
            .collect()
    }

    /// `"settlement": "async"` marks a request, which the provider settles after the transaction.
    /// `"atomic"` and no key mean that the transaction settles it.
    pub(super) fn settlement(&mut self, object: &mut Object<'_>) -> u8 {
        let Some(node) = object.field("settlement") else {
            return 0;
        };

        match node.str(&mut self.sink) {
            Some("async") => INTERFACE_SETTLES_LATER,
            Some("atomic") | None => 0,
            Some(other) => {
                self.sink.push(
                    Diagnostic::new(Code::InvalidValue, &node.pointer, format!("`{other}` is not a settlement"))
                        .help("the settlements are `atomic` and `async`"),
                );
                0
            }
        }
    }

    /// A read moves nothing and no one signs it. Its outputs are what it reads.
    pub(super) fn check_read(
        &mut self,
        pointer: &str,
        drafts: &[InputDraft<'_>],
        schema: &Schema,
        flags: u8,
        conditions: usize,
    ) {
        if !schema.read {
            return;
        }

        let intent_output = schema.outputs.iter().any(|output| {
            let value_type = output.shape.value_type;

            value_type.base == BaseType::StatedIntent && value_type.array
        });
        let findings = [
            (conditions > 0, "postConditions", "a read interface has no postconditions, because a read moves nothing"),
            (flags & INTERFACE_SETTLES_LATER != 0, "settlement", "a read interface settles nothing"),
            (drafts.iter().any(|draft| draft.signer), "inputs", "no one signs a read, so no input is a signer"),
            (schema.outputs.is_empty(), "outputs", "a read interface needs at least one output: what it reads"),
            (intent_output, "outputs", "a read's `intent` output is one intent, not a list"),
        ];

        findings.into_iter().filter(|(fails, ..)| *fails).for_each(|(_, key, message)| {
            self.sink.push(Diagnostic::new(Code::InvalidValue, &format!("{pointer}/{key}"), message));
        });
    }

    pub(super) fn encode_input(&mut self, draft: &InputDraft<'_>, names: &Names<'_>) -> InputV1 {
        let value_type = draft.field.shape.value_type;
        let pointer = &draft.name_node.pointer;
        let amount_mint =
            draft.amount_unit.as_ref().and_then(|unit| self.resolve_amount_mint(value_type, pointer, unit, names));

        let input = InputV1::new(
            self.pool.add(draft.field.name.as_bytes()),
            draft.field.shape.value_type,
            draft.signer,
            draft.field.shape.optional,
            amount_mint.unwrap_or_default(),
        );
        let input = match draft.no_effect {
            true => input.without_effect(),
            false => input,
        };

        match draft.rank {
            Some(rank) => input.ranked(rank),
            None => input,
        }
    }

    /// A rank orders the routes of a client by a `u64` that each route's quote fills, so it needs a
    /// `from`, and an interface ranks one input at most.
    pub(super) fn check_ranks(&mut self, drafts: &[InputDraft<'_>]) {
        let ranked: Vec<&InputDraft<'_>> = drafts.iter().filter(|draft| draft.rank.is_some()).collect();
        let u64_type = ValueType { base: BaseType::U64, array: false };

        for draft in &ranked {
            let from = matches!(draft.source, Some(super::sources::SourceDraft::From(_)));

            if draft.field.shape.value_type != u64_type || !from {
                self.sink.push(
                    Diagnostic::new(
                        Code::InvalidValue,
                        &draft.name_node.pointer,
                        format!("`{}` states a rank, which only a `u64` that a read fills takes", draft.field.name),
                    )
                    .help("give the input `\"type\": \"u64\"` and a `from` such as `{reads.quote.outputs.minOut}`"),
                );
            }
        }

        if let [_, second, ..] = ranked.as_slice() {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &second.name_node.pointer,
                "an interface ranks one input at most",
            ));
        }
    }

    /// A client can offer every input: the display names it, the client fills it, or it is an
    /// option. A required input that none of these covers has no place in the command.
    pub(super) fn check_display_coverage(&mut self, drafts: &[InputDraft<'_>], display: &[u8]) {
        let Ok(template) = sdp_intents_spec::Template::parse(display, sdp_intents_spec::TemplateScope::VALUES) else {
            return;
        };

        for (draft, index) in drafts.iter().zip(0u8..) {
            let shown = template.placeholders().any(|placeholder| placeholder == Ok(Placeholder::Input(index)));

            if shown || draft.signer || draft.field.shape.optional || draft.source.is_some() {
                continue;
            }

            self.sink.push(
                Diagnostic::new(
                    Code::InvalidValue,
                    &draft.name_node.pointer,
                    format!("the display does not name the input `{}`, and no client fills it", draft.field.name),
                )
                .help("name it in the display, give it `from`, `default` or `new`, or make it optional"),
            );
        }
    }
}

fn read_input<'v>(node: &Node<'v>, sink: &mut Sink) -> Option<InputDraft<'v>> {
    let mut object = node.object(sink)?;
    let name_node = object.required("name", sink);
    let name = name_node.as_ref().and_then(|name| name.str(sink)).map(str::to_owned);
    let value_type =
        object.required("type", sink).and_then(|value_type| read_value_type(&value_type, sink)).map(stated);
    let signer = object.field("signer").and_then(|signer| signer.bool(sink)).unwrap_or(false);
    let optional = object.field("optional").and_then(|optional| optional.bool(sink)).unwrap_or(false);
    let amount_unit = object.field("display").and_then(|display| read_display(&display, sink));
    let source = super::sources::read_source(object.field("from"), object.field("default"), object.field("new"), sink);
    let no_effect = object.field("affects").and_then(|affects| affects.bool(sink)) == Some(false);
    let label_kind = object.field("labelKind").and_then(|kind| read_label_kind(&kind, sink));
    let rank = object.field("rank").and_then(|rank| read_rank(&rank, sink));
    object.finish(sink);

    Some(InputDraft {
        field: Field { name: name?, shape: Shape { value_type: value_type.unwrap_or(PLACEHOLDER), optional } },
        name_node: name_node?,
        signer,
        amount_unit,
        label_kind,
        source,
        no_effect,
        rank,
        failed: value_type.is_none(),
    })
}

/// `"rank": "higher"` or `"rank": "lower"`: the order in which a client ranks routes (spec 1.14).
pub(crate) fn read_rank(node: &Node<'_>, sink: &mut Sink) -> Option<Rank> {
    match node.str(sink)? {
        "higher" => Some(Rank::Higher),
        "lower" => Some(Rank::Lower),
        other => {
            let finding = format!("expected `higher` or `lower`, found `{other}`");
            sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, finding));
            None
        }
    }
}

fn read_label_kind(kind: &Node<'_>, sink: &mut Sink) -> Option<String> {
    let text = kind.str(sink)?;
    let checked = sdp_intents_spec::labels::check_kind(text).map(|()| text.to_owned());

    checked.map_err(|error| sink.push(Diagnostic::new(Code::InvalidValue, &kind.pointer, error.to_string()))).ok()
}

/// An `intent` input is an intent that the signer states, and an `intent` output one that the
/// recipe's accounts hold.
fn stated(value_type: ValueType) -> ValueType {
    match value_type.base {
        BaseType::Intent => ValueType { base: BaseType::StatedIntent, ..value_type },
        BaseType::U8
        | BaseType::U16
        | BaseType::U32
        | BaseType::U64
        | BaseType::U128
        | BaseType::I8
        | BaseType::I16
        | BaseType::I32
        | BaseType::I64
        | BaseType::I128
        | BaseType::Bool
        | BaseType::Address
        | BaseType::Mint
        | BaseType::String
        | BaseType::Bytes
        | BaseType::StatedIntent => value_type,
    }
}

/// `{ "amount": { "mint": "{inputs.mint}" } }`, or `{ "amount": { "decimals": "{inputs.decimals}" } }`
/// for a mint that the intent creates.
fn read_display<'v>(node: &Node<'v>, sink: &mut Sink) -> Option<UnitNode<'v>> {
    let mut display = node.object(sink)?;
    let amount = display.required("amount", sink);
    display.finish(sink);

    let amount = amount?;
    let pointer = amount.pointer.clone();
    let mut amount = amount.object(sink)?;
    let mint = amount.field("mint");
    let decimals = amount.field("decimals");
    amount.finish(sink);

    match (mint, decimals) {
        (Some(node), None) => Some(UnitNode { kind: UnitKind::Mint, node }),
        (None, Some(node)) => Some(UnitNode { kind: UnitKind::Decimals, node }),
        (Some(_), Some(_)) | (None, None) => {
            sink.push(Diagnostic::new(Code::InvalidValue, &pointer, "an amount display names a `mint` or `decimals`"));
            None
        }
    }
}

fn read_output<'v>(node: &Node<'v>, sink: &mut Sink) -> Option<OutputDraft<'v>> {
    let mut object = node.object(sink)?;
    let name_node = object.required("name", sink);
    let name = name_node.as_ref().and_then(|name| name.str(sink).map(str::to_owned));
    let value_type = object.required("type", sink).and_then(|value_type| read_value_type(&value_type, sink));
    let amount_unit = object.field("display").and_then(|display| read_display(&display, sink));
    let label_kind = object.field("labelKind").and_then(|kind| read_label_kind(&kind, sink));
    let optional = object.field("optional").and_then(|optional| optional.bool(sink)).unwrap_or(false);
    let rent_payer = object.field("rentPayer");
    let (witness, check) = match object.field("builds") {
        Some(builds) => (None, super::intent_checks::read_check(builds, rent_payer, sink)),
        None => (super::sources::read_witness(object.field("from"), rent_payer, node, sink), None),
    };
    object.finish(sink);

    let display = amount_unit.zip(name_node).map(|(unit, name)| AmountDisplay { name_pointer: name.pointer, unit });
    let field = Field { name: name?, shape: Shape { value_type: value_type?, optional } };

    Some(OutputDraft { field, witness, check, display, label_kind })
}

/// A read's `intent` output holds a stated intent's document, which a client takes as a witness.
fn read_output_type(draft: OutputDraft<'_>, read: bool) -> OutputDraft<'_> {
    let value_type = draft.field.shape.value_type;

    match read && value_type.base == BaseType::Intent {
        true => {
            let value_type = ValueType { base: BaseType::StatedIntent, ..value_type };
            let shape = Shape { value_type, ..draft.field.shape };

            OutputDraft { field: Field { shape, ..draft.field }, ..draft }
        }
        false => draft,
    }
}

impl Build {
    /// The display places the decimal point with the mint's decimals, or with a `u8` that holds them,
    /// so the input must be an unsigned integer. From spec 1.14 a mint can be an address, such as
    /// SOL's, which the addresses table holds.
    fn resolve_amount_mint(
        &mut self,
        value_type: ValueType,
        name_pointer: &str,
        unit: &UnitNode<'_>,
        names: &Names<'_>,
    ) -> Option<ValueRefV1> {
        let node = &unit.node;
        let resolved = match parse_value(node.str(&mut self.sink)?) {
            Ok(ValueText::Reference(reference)) => names.resolve(reference, &node.pointer, &mut self.sink)?,
            Ok(ValueText::Literal(text)) if unit.kind == UnitKind::Mint => {
                let mint = reported(crate::encoding::address(&text), node, &mut self.sink)?;
                let index = self.addresses.index(Address(mint));

                Resolved { value: ValueRefV1 { source: ValueSource::Address.into(), index }, shape: MINT }
            }
            Ok(ValueText::Literal(_)) => {
                self.sink.push(
                    Diagnostic::new(
                        Code::InvalidValue,
                        &node.pointer,
                        "the decimals of an amount display name a reference",
                    )
                    .help("name a u8 input such as `{inputs.decimals}`, or name the mint"),
                );

                return None;
            }
            Err(reason) => {
                self.sink.push(Diagnostic::new(Code::BadTemplate, &node.pointer, reason));
                return None;
            }
        };

        let (expected, message) = match unit.kind {
            UnitKind::Mint => (BaseType::Mint, "the mint of an amount display must name a `mint`"),
            UnitKind::Decimals => (BaseType::U8, "the decimals of an amount display must name a `u8`"),
        };

        if resolved.shape.value_type != (ValueType { base: expected, array: false }) {
            self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, message));
            return None;
        }

        if value_type.array || !value_type.base.is_unsigned() {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                name_pointer,
                "an amount display needs an unsigned integer",
            ));
            return None;
        }

        Some(resolved.value)
    }
}

const MINT: Shape = Shape { value_type: ValueType { base: BaseType::Mint, array: false }, optional: false };
