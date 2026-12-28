//! An input that reads a measured output of an earlier intent of a plan, such as
//! `{ "from": { "intent": 0, "output": "received" } }`. The intent states zero for the input, and
//! `execute` replaces the zero with the output's value (`DESIGN.md`, 4.7). An increase is a `u64`
//! that an outflow takes, and one input reads it. The simulation of the plan checks that the output
//! and the spend are of one holding. A field goes to any input of its type, and any number of inputs
//! read it.

use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::wire::{Inputs, MeasuredOutputs};
use intents_spec::{
    BaseType, Implementation, Index, Interface, Measurement, RecipeKind, SpecError, ValueRef, ValueType,
};

use crate::borsh::encode;
use crate::diagnostic::{Code, Diagnostic};
use crate::intent::{CompiledIntent, IntentSources, TargetDocuments};
use crate::reader::{list, Node, Sink};
use crate::scope::Field;
use crate::suggest::closest;

const AMOUNT: ValueType = ValueType { base: BaseType::U64, array: false };

/// The intents of the plan before one that reads them. An entry that does not compile is `None`.
pub(crate) type EarlierIntents<'e, 'c> = &'e [Option<CompiledIntent<'c>>];

/// `node` states a reference and no value.
pub(crate) fn is_reference(node: &Node<'_>) -> bool {
    node.value.get("from").is_some()
}

/// The input that holds a reference, and what the intent has read before it.
pub(crate) struct ChainTarget<'t, 'c> {
    pub(crate) index: Index<Inputs>,
    pub(crate) documents: TargetDocuments<'t>,
    pub(crate) sources: IntentSources<'t, 'c>,
    pub(crate) read: &'t [ChainedInputV1],
}

pub(crate) fn read_reference(
    node: &Node<'_>,
    field: &Field,
    target: ChainTarget<'_, '_>,
    sink: &mut Sink,
) -> Option<ChainedInputV1> {
    let reference = Reference::read(node, field, sink)?;
    let resolved = match target.sources.earlier {
        None => Err(reference.refuse("is not in a plan that the registry runs")),
        Some(earlier) => reference.resolve(target.index, target.documents, earlier).and_then(|resolved| {
            let mut read_before = earlier.iter().flatten().flat_map(|intent| &intent.chained).chain(target.read);
            let read_again = resolved.is_some_and(|resolved| {
                resolved.source == Source::Increase
                    && read_before.any(|other| read_same_output(other, &resolved.chained))
            });

            match read_again {
                true => Err(reference.refuse("is the second that reads it")),
                false => Ok(resolved.map(|resolved| resolved.chained)),
            }
        }),
    };

    resolved.unwrap_or_else(|diagnostic| {
        sink.push(diagnostic);

        None
    })
}

/// What the output that a reference reads measures.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Increase,
    Field,
}

/// A reference in binary form, and what its output measures.
#[derive(Clone, Copy)]
struct Resolved {
    chained: ChainedInputV1,
    source: Source,
}

/// A reference as the JSON states it, with the place of the input that holds it.
struct Reference<'n> {
    input: &'n Field,
    pointer: &'n str,
    intent: u8,
    output: &'n str,
}

impl<'n> Reference<'n> {
    fn read(node: &'n Node<'_>, input: &'n Field, sink: &mut Sink) -> Option<Self> {
        let mut object = node.object(sink)?;
        let from = object.required("from", sink)?;
        object.finish(sink);

        let mut source = from.object(sink)?;
        let intent = source.required("intent", sink);
        let output = source.required("output", sink);
        source.finish(sink);

        let intent = encode(&intent?, ValueType { base: BaseType::U8, array: false }, sink)?;

        Some(Self { input, pointer: &node.pointer, intent: *intent.first()?, output: output?.str(sink)? })
    }

    /// The reference in binary form. `index` is the position of the input, and `documents` are of
    /// the intent that holds it. `None` when the intent that it reads does not compile.
    fn resolve(
        &self,
        index: Index<Inputs>,
        documents: TargetDocuments<'_>,
        earlier: EarlierIntents<'_, '_>,
    ) -> Result<Option<Resolved>, Diagnostic> {
        let source =
            earlier.get(usize::from(self.intent)).ok_or_else(|| self.refuse("can read only an earlier intent"))?;
        let Some(source) = source else { return Ok(None) };
        let (output, measured) = self.measured_output(source)?;
        let chained = ChainedInputV1 { input: index, step: Index::new(self.intent), output };

        let spent = match (documents.spends(index), measured) {
            (Err(error), _) => return Err(self.refuse(&error.to_string())),
            (Ok(None), _) => return Err(self.refuse("belongs to a recipe that cannot build at the amount")),
            (Ok(Some(spent)), Source::Increase) => spent,
            (Ok(Some(_)), Source::Field) => true,
        };

        match spent {
            true => Ok(Some(Resolved { chained, source: measured })),
            false => Err(self.refuse("is not the most that an outflow takes")),
        }
    }

    /// An increase is a `u64` into a required `u64`. A field goes into a required input of exactly its
    /// type.
    fn measured_output(&self, source: &CompiledIntent<'_>) -> Result<(Index<MeasuredOutputs>, Source), Diagnostic> {
        let measured_outputs = &source.interface.schema.measured_outputs;
        let names = || measured_outputs.iter().map(|output| output.name.as_str());
        let Some((output, index)) = measured_outputs.iter().zip(0u8..).find(|(output, _)| output.name == self.output)
        else {
            let refusal = self.refuse(&format!("reads an unknown measured output of `{}`", source.interface.id));

            return Err(match closest(self.output, names()) {
                Some(known) => refusal.help(format!("did you mean `{known}`?")),
                None => refusal.help(format!("its measured outputs are: {}", list(&names().collect::<Vec<_>>()))),
            });
        };

        let wanted = output.shape.value_type;
        let fits = |wanted: ValueType| !self.input.shape.optional && self.input.shape.value_type == wanted;

        match source.measurement(index).unwrap_or(None) {
            Some(Source::Increase) if wanted == AMOUNT && fits(AMOUNT) => Ok((Index::new(index), Source::Increase)),
            Some(Source::Increase) if wanted == AMOUNT => Err(self.refuse("is no required `u64`")),
            Some(Source::Field) if fits(wanted) => Ok((Index::new(index), Source::Field)),
            Some(Source::Field) => Err(self.refuse("is no required input of the field's type")),
            Some(Source::Increase) | None => {
                Err(self.refuse("reads an output that is no measured increase in `u64` and no field"))
            }
        }
    }

    /// Every message names the input, the intent that it reads, and the output.
    fn refuse(&self, reason: &str) -> Diagnostic {
        let Self { input, pointer, intent, output } = self;
        let message = format!("`{}` cannot read `{output}` of intent {intent}: the input {reason}", input.name);

        Diagnostic::new(Code::InvalidValue, pointer, message)
    }
}

/// Whether two inputs read one measured output. The second would spend the amount again.
fn read_same_output(first: &ChainedInputV1, second: &ChainedInputV1) -> bool {
    (first.step, first.output) == (second.step, second.output)
}

impl CompiledIntent<'_> {
    /// What the implementation measures output `output` as, when a later intent can read it.
    fn measurement(&self, output: u8) -> Result<Option<Source>, SpecError> {
        let implementation = Implementation::parse(&self.implementation.bytes)?;
        let binding =
            implementation.implementation_measured_outputs()?.iter().find(|binding| u8::from(binding.output) == output);

        Ok(match binding.map(|binding| binding.source()).transpose()? {
            Some(Measurement::Increase { .. }) => Some(Source::Increase),
            Some(Measurement::Field { .. }) => Some(Source::Field),
            Some(Measurement::Decrease { .. }) | None => None,
        })
    }
}

impl TargetDocuments<'_> {
    /// Whether an outflow takes at most `input`. `None` for a recipe that `execute` cannot build at
    /// another amount.
    fn spends(&self, input: Index<Inputs>) -> Result<Option<bool>, SpecError> {
        let Some(implementation) = self.implementation else { return Ok(Some(true)) };
        let implementation = Implementation::parse(&implementation.bytes)?;
        let interface = Interface::parse(&self.interface.bytes)?;

        match implementation.recipe()? {
            RecipeKind::Static | RecipeKind::Program => {}
            RecipeKind::Remote
            | RecipeKind::RemoteTransaction
            | RecipeKind::Shielded
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => return Ok(None),
        }

        interface.post_conditions()?.iter().chain(implementation.implementation_post_conditions()?).try_fold(
            Some(false),
            |spent, condition| {
                let outflow = condition.decode()?.outflow();
                let takes_input = outflow.is_some_and(|outflow| outflow.amount == ValueRef::Input(input));

                Ok(spent.map(|spent| spent || takes_input))
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::Report;
    use crate::test_support::{edit, full_catalog, with_reads};
    use crate::Catalog;

    const PLAN: &str = r#"{
      "spec": "intents@1",
      "kind": "plan",
      "payers": { "fee": "5tzFkiKscXHK5ZXCGbXZxdw7gTjjD1mBwuoFbhUvuAi9" },
      "intents": [
        {
          "interface": "chewing.glass/token.swap@^2",
          "implementation": "chewing.glass/orca.whirlpools.swap.toSol@^2",
          "inputs": {
            "owner": "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM",
            "sell": "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
            "buy": "11111111111111111111111111111111",
            "amount": "100000000",
            "minOut": "500000000",
            "pool": "Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE"
          }
        },
        {
          "interface": "chewing.glass/stake.liquid@^2",
          "implementation": "chewing.glass/splStakePool.liquid@^2",
          "inputs": {
            "owner": "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM",
            "pool": "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb",
            "amount": { "from": { "intent": 0, "output": "received" } },
            "minOut": "400000000"
          }
        }
      ]
    }"#;
    const REFERENCE: &str = r#"{ "from": { "intent": 0, "output": "received" } }"#;

    const DEFINITIONS: &str =
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass/implementations");

    fn chain_catalog() -> Catalog {
        let mut catalog = with_reads(full_catalog()).compile_read_implementations(std::path::Path::new(DEFINITIONS));
        for interface in [
            include_str!("../../../../definitions/chewing.glass/interfaces/token/swap.json"),
            include_str!("../../../../definitions/chewing.glass/interfaces/stake/liquid.json"),
        ] {
            catalog.compile_interface(interface).unwrap();
        }

        for implementation in [
            include_str!("../../../../definitions/chewing.glass/implementations/orca/whirlpools/swap/toSol.json"),
            include_str!("../../../../definitions/chewing.glass/implementations/splStakePool/liquid.json"),
        ] {
            catalog.compile_implementation(implementation).unwrap();
        }

        catalog
    }

    /// The one refusal of `plan`: the place of the reference, then the message.
    fn refusal(plan: &str) -> [String; 2] {
        let catalog = chain_catalog();
        let Report { diagnostics, .. } = catalog.compile_plan(plan).unwrap_err();
        let [diagnostic] = diagnostics.try_into().unwrap();

        [diagnostic.pointer, diagnostic.message]
    }

    #[test]
    fn the_intent_states_zero_and_the_plan_keeps_the_reference() {
        let catalog = chain_catalog();
        let chained = catalog.compile_plan(PLAN).unwrap();
        let zero = edit(PLAN, REFERENCE, "\"0\"");
        let zero = catalog.compile_plan(&zero).unwrap();
        let reference = ChainedInputV1 { input: Index::new(2), step: Index::new(0), output: Index::new(0) };

        assert_eq!(chained.intents[1].bytes, zero.intents[1].bytes);
        assert_eq!(chained.intents[1].chained, [reference]);
        assert!(chained.intents[0].chained.is_empty());
    }

    #[test]
    fn refuses_an_output_that_the_earlier_intent_does_not_declare() {
        assert_eq!(refusal(&edit(PLAN, "\"received\"", "\"recieved\"")), ["/intents/1/inputs/amount", "`amount` cannot read `recieved` of intent 0: the input reads an unknown measured output of `chewing.glass/token.swap`"]);
    }

    #[test]
    fn refuses_a_later_intent_and_the_intent_itself() {
        for intent in ["1", "2"] {
            let plan = edit(PLAN, "\"intent\": 0", &format!("\"intent\": {intent}"));

            assert_eq!(
                refusal(&plan),
                [
                    "/intents/1/inputs/amount",
                    &format!(
                        "`amount` cannot read `received` of intent {intent}: the input can read only an earlier intent"
                    )
                ]
            );
        }
    }

    #[test]
    fn refuses_a_second_read_of_one_output() {
        let stake = PLAN.split_once("},\n        {").unwrap().1.rsplit_once("}\n      ]").unwrap().0;
        let plan = edit(PLAN, "\n        }\n      ]", &format!("\n        }},\n        {{{stake}}}\n      ]"));

        assert_eq!(
            refusal(&plan),
            [
                "/intents/2/inputs/amount",
                "`amount` cannot read `received` of intent 0: the input is the second that reads it"
            ]
        );
    }

    #[test]
    fn refuses_an_input_that_is_no_amount() {
        let plan = edit(PLAN, "\"Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb\"", REFERENCE);
        let plan = plan.replacen(&format!("\"amount\": {REFERENCE}"), "\"amount\": \"1\"", 1);

        assert_eq!(
            refusal(&plan),
            ["/intents/1/inputs/pool", "`pool` cannot read `received` of intent 0: the input is no required `u64`"]
        );
    }

    #[test]
    fn refuses_an_input_that_no_outflow_takes() {
        let plan = edit(PLAN, REFERENCE, "\"1\"");

        assert_eq!(
            refusal(&edit(&plan, "\"400000000\"", REFERENCE)),
            [
                "/intents/1/inputs/minOut",
                "`minOut` cannot read `received` of intent 0: the input is not the most that an outflow takes"
            ]
        );
    }

    const RECORD_INTERFACE: &str = r#"{
      "spec": "intents@1", "kind": "interface", "id": "chewing.glass/test.record", "version": "1.0.0",
      "inputs": [{ "name": "authority", "type": "address", "signer": true }, { "name": "value", "type": "u64" }],
      "outputs": [],
      "display": "record {inputs.value} as {inputs.authority}",
      "measuredOutputs": [{ "name": "recorded", "type": "u64" }, { "name": "wide", "type": "u128" }]
    }"#;
    const RECORD: &str = r#"{
      "spec": "intents@1", "kind": "implementation", "id": "chewing.glass/test-record", "version": "1.0.0",
      "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
      "implements": "chewing.glass/test.record@^1",
      "message": "record {inputs.value} as {inputs.authority}",
      "recipe": {
        "kind": "static",
        "accounts": [{ "name": "authority", "address": "{inputs.authority}", "writable": true, "signer": true }],
        "instructions": [{
          "program": "4nYmBfPS3y66obVLJzRpXZvnj7TjsrLykNj5CWGu4MyS",
          "accounts": ["authority"],
          "data": [{ "value": "{inputs.value}", "encoding": "u64le" }]
        }]
      },
      "measured": {
        "recorded": { "field": { "account": "{accounts.authority}", "owner": "4nYmBfPS3y66obVLJzRpXZvnj7TjsrLykNj5CWGu4MyS", "offset": "8" } },
        "wide": { "field": { "account": "{accounts.authority}", "owner": "4nYmBfPS3y66obVLJzRpXZvnj7TjsrLykNj5CWGu4MyS", "offset": "8" } }
      },
      "postConditions": [{ "invokesOnly": ["4nYmBfPS3y66obVLJzRpXZvnj7TjsrLykNj5CWGu4MyS"] }]
    }"#;
    const FIELD: &str = r#"{ "from": { "intent": 0, "output": "recorded" } }"#;

    /// `PLAN` with a record in place of the swap, and `amount`, `minOut` and `pool` as `amount`,
    /// `min_out` and `pool` give them.
    fn record_plan(amount: &str, min_out: &str, pool: &str) -> String {
        let swap = PLAN.split_once("{\n          \"interface\": \"chewing.glass/token.swap@^2\"").unwrap().1;
        let swap = swap.split_once("},\n        {").unwrap().0;
        let record = r#"
          "interface": "chewing.glass/test.record@^1",
          "implementation": "chewing.glass/test-record@^1",
          "inputs": { "authority": "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM", "value": "7" }
        "#;
        let plan = edit(PLAN, &format!("\"interface\": \"chewing.glass/token.swap@^2\"{swap}"), record);
        let plan = edit(&plan, &format!("\"amount\": {REFERENCE}"), &format!("\"amount\": {amount}"));
        let plan = edit(&plan, "\"minOut\": \"400000000\"", &format!("\"minOut\": {min_out}"));

        edit(&plan, "\"Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb\"", pool)
    }

    fn field_catalog() -> Catalog {
        let mut catalog = chain_catalog();
        catalog.compile_interface(RECORD_INTERFACE).unwrap();
        catalog.compile_implementation(RECORD).unwrap();

        catalog
    }

    /// A field goes to any input of its type, and two inputs read it. `minOut` bounds no outflow.
    #[test]
    fn two_inputs_read_one_field() {
        let plan = record_plan(FIELD, FIELD, "\"Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb\"");
        let catalog = field_catalog();
        let compiled = catalog.compile_plan(&plan).unwrap();
        let read = |input| ChainedInputV1 { input: Index::new(input), step: Index::new(0), output: Index::new(0) };

        assert_eq!(compiled.intents[1].chained, [read(2), read(3)]);
    }

    #[test]
    fn refuses_a_field_in_an_input_of_another_type() {
        let wide = FIELD.replace("recorded", "wide");
        let cases = [
            (record_plan("\"1\"", "\"1\"", FIELD), "/intents/1/inputs/pool", "`pool` cannot read `recorded`"),
            (
                record_plan(&wide, "\"1\"", "\"Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb\""),
                "/intents/1/inputs/amount",
                "`amount` cannot read `wide`",
            ),
        ];

        for (plan, pointer, start) in cases {
            let Report { diagnostics, .. } = field_catalog().compile_plan(&plan).unwrap_err();
            let [diagnostic] = diagnostics.try_into().unwrap();

            assert_eq!(diagnostic.pointer, pointer);
            assert_eq!(
                diagnostic.message,
                format!("{start} of intent 0: the input is no required input of the field's type")
            );
        }
    }

    #[test]
    fn refuses_a_reference_that_the_registry_does_not_fill() {
        let built_only =
            edit(PLAN, "\"kind\": \"plan\",", "\"kind\": \"plan\", \"options\": { \"delivery\": \"builtOnly\" },");

        assert_eq!(
            refusal(&built_only),
            [
                "/intents/1/inputs/amount",
                "`amount` cannot read `received` of intent 0: the input is not in a plan that the registry runs"
            ]
        );
    }
}
