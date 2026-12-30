//! Compiles a plan request: the payers, the cluster, and the priority fee once, then each intent.
//! Each intent compiles to the binary form of an intent document. `cluster` is a name, such as
//! `mainnet`, or a genesis hash. It is not stored, and each implementation must be for it.

use intents_spec::{Address, BaseType, ValueType};
use serde_json::Value;

use crate::borsh::encode;
use crate::catalog::Catalog;
use crate::diagnostic::{Code, Diagnostic, Report};
use crate::encoding::address;
use crate::envelope::{parse_json, read_kind, reported, root};
use crate::implementation::{cluster_text, read_cluster};
use crate::intent::{read_intent, CompiledIntent, IntentSources};
use crate::reader::{named, Node, Sink};

/// A plan request in binary form: its intents, in the order of their segments in the transaction,
/// and what they share.
#[derive(Clone, Debug)]
pub struct CompiledPlan<'c> {
    pub intents: Vec<CompiledIntent<'c>>,
    pub payers: PlanPayers,
    pub priority_fee_lamports: u64,
    /// How long after planning the transaction can land. `execute` refuses it after that.
    pub valid_for_seconds: u64,
    pub output: PlanOutput,
    pub delivery: Delivery,
    /// The signer's book, whose labels the messages print (`DESIGN.md`, 4.5).
    pub labels: Option<Address>,
    /// The account that the person signs as. The messages print the own labels of the principal
    /// only when it is this account (`DESIGN.md`, 4.5, "Own labels").
    pub reviewer: Option<Address>,
}

/// How a plan delivers the built instructions. The signed intent does not hold it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Delivery {
    /// The registry builds the instructions onchain and checks the postconditions.
    #[default]
    Registry,
    /// The transaction holds only the built instructions, with no registry call. A builder's own
    /// tests and a provider's signed transaction use it.
    BuiltOnly,
}

/// About one blockhash lifetime.
pub const DEFAULT_VALID_FOR_SECONDS: u64 = 60;

/// What `prepare` returns: a compiled v1 transaction, or the instructions alone for a caller that
/// compiles its own transaction, of any version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlanOutput {
    #[default]
    Transaction,
    Instructions,
}

/// The plan's options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PlanOptions {
    priority_fee_lamports: u64,
    valid_for_seconds: u64,
    output: PlanOutput,
    delivery: Delivery,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self {
            priority_fee_lamports: 0,
            valid_for_seconds: DEFAULT_VALID_FOR_SECONDS,
            output: PlanOutput::default(),
            delivery: Delivery::default(),
        }
    }
}

/// `rent` defaults to `fee`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanPayers {
    pub fee: Address,
    pub rent: Address,
}

pub(crate) fn compile_plan<'c>(text: &str, catalog: &'c Catalog) -> Result<CompiledPlan<'c>, Report> {
    let value = parse_json(text)?;
    let mut sink = Sink::default();
    let compiled = compile(&value, catalog, &mut sink);

    sink.into_result(compiled)
}

fn compile<'c>(value: &Value, catalog: &'c Catalog, sink: &mut Sink) -> Option<CompiledPlan<'c>> {
    let mut object = root(value, sink)?;
    read_kind(&mut object, "plan", sink);

    let payers = object.required("payers", sink).and_then(|node| read_payers(&node, sink));
    let options = object.field("options").map_or(Some(PlanOptions::default()), |node| read_options(&node, sink));
    let cluster = object.field("cluster").map(|node| (read_cluster(&node, sink), node.pointer.clone()));
    let labels =
        object.field("labels").map(|node| node.str(sink).and_then(|text| reported(address(text), &node, sink)));
    let reviewer =
        object.field("reviewer").map(|node| node.str(sink).and_then(|text| reported(address(text), &node, sink)));
    let entries = object.required("intents", sink).and_then(|node| node.array(sink));
    let pointer = format!("{}/intents", object.pointer());
    object.finish(sink);

    let entries = entries?;

    if entries.is_empty() {
        sink.push(Diagnostic::new(Code::InvalidValue, &pointer, "a plan holds at least one intent"));
    }

    let registry_runs = options.is_none_or(|options| options.delivery == Delivery::Registry);
    let mut intents: Vec<Option<CompiledIntent<'c>>> = Vec::with_capacity(entries.len());

    for node in &entries {
        let sources = IntentSources { catalog, earlier: registry_runs.then_some(intents.as_slice()) };
        let intent = node.object(sink).and_then(|mut entry| {
            let intent = read_intent(&mut entry, sources, sink);
            entry.finish(sink);

            intent
        });
        intents.push(intent);
    }

    if let Some((Some(cluster), pointer)) = cluster {
        check_cluster(&cluster, &intents, &pointer, sink);
    }

    Some(CompiledPlan {
        intents: intents.into_iter().collect::<Option<Vec<_>>>()?,
        payers: payers?,
        priority_fee_lamports: options?.priority_fee_lamports,
        valid_for_seconds: options?.valid_for_seconds,
        output: options?.output,
        delivery: options?.delivery,
        labels: match labels {
            None => None,
            Some(book) => Some(Address(book?)),
        },
        reviewer: match reviewer {
            None => None,
            Some(reviewer) => Some(Address(reviewer?)),
        },
    })
}

fn read_payers(node: &Node<'_>, sink: &mut Sink) -> Option<PlanPayers> {
    let mut object = node.object(sink)?;
    let read = |node: Node<'_>, sink: &mut Sink| node.str(sink).and_then(|text| reported(address(text), &node, sink));

    let fee = object.required("fee", sink).and_then(|node| read(node, sink)).map(Address);
    let rent = object.field("rent").map(|node| read(node, sink).map(Address));
    object.finish(sink);

    let fee = fee?;

    Some(PlanPayers { fee, rent: rent.unwrap_or(Some(fee))? })
}

/// The total priority fee, how long the transaction can land, and what `prepare` returns.
fn read_options(node: &Node<'_>, sink: &mut Sink) -> Option<PlanOptions> {
    let mut object = node.object(sink)?;
    let priority_fee = object.field("priorityFeeLamports").map_or(Some(0), |node| read_u64(&node, sink));
    let valid_for_seconds =
        object.field("validForSeconds").map_or(Some(DEFAULT_VALID_FOR_SECONDS), |node| match read_u64(&node, sink)? {
            0 => {
                sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, "`validForSeconds` is at least 1"));
                None
            }
            seconds => Some(seconds),
        });
    let output = object.field("output").map_or(Some(PlanOutput::Transaction), |node| {
        named(
            &node,
            &[("transaction", PlanOutput::Transaction), ("instructions", PlanOutput::Instructions)],
            "outputs",
            sink,
        )
    });
    let delivery = object.field("delivery").map_or(Some(Delivery::Registry), |node| {
        named(&node, &[("registry", Delivery::Registry), ("builtOnly", Delivery::BuiltOnly)], "deliveries", sink)
    });
    object.finish(sink);

    Some(PlanOptions {
        priority_fee_lamports: priority_fee?,
        valid_for_seconds: valid_for_seconds?,
        output: output?,
        delivery: delivery?,
    })
}

fn read_u64(node: &Node<'_>, sink: &mut Sink) -> Option<u64> {
    let bytes = encode(node, ValueType { base: BaseType::U64, array: false }, sink)?;

    bytes.try_into().ok().map(u64::from_le_bytes)
}

/// Each implementation of the plan must be for the plan's cluster.
fn check_cluster(cluster: &Address, intents: &[Option<CompiledIntent<'_>>], pointer: &str, sink: &mut Sink) {
    let other = intents.iter().flatten().find_map(|intent| {
        let implementation = intents_spec::Implementation::parse(&intent.implementation.bytes).ok()?;

        (implementation.cluster() != cluster).then(|| (intent.implementation.id.to_string(), *implementation.cluster()))
    });

    if let Some((id, implementation_cluster)) = other {
        sink.push(Diagnostic::new(
            Code::InvalidValue,
            pointer,
            format!(
                "the plan is for {}, and `{id}` is for {}",
                cluster_text(cluster),
                cluster_text(&implementation_cluster)
            ),
        ));
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::test_support::{edit, full_catalog};

    const PLAN: &str = include_str!("../../../../fixtures/plans/mainnet/usdc-and-sol-transfers.json");

    #[test]
    fn the_plan_holds_the_payers_and_the_priority_fee() {
        let catalog = full_catalog();
        let plan = compile_plan(PLAN, &catalog).unwrap();

        assert_eq!(plan.intents.len(), 2);
        assert_eq!(plan.payers.fee, plan.payers.rent);
        assert_eq!(plan.priority_fee_lamports, 5_000);
        assert_eq!(plan.output, PlanOutput::Transaction);
        assert_eq!(plan.intents[1].implementation.id.name, "system.token.transfer");
    }

    /// A cluster is a name or a genesis hash, and every implementation must be for it.
    #[test]
    fn every_implementation_is_for_the_plan_cluster() {
        let catalog = full_catalog();
        let named =
            edit(PLAN, "\"cluster\": \"5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d\"", "\"cluster\": \"mainnet\"");
        let devnet =
            edit(PLAN, "\"cluster\": \"5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d\"", "\"cluster\": \"devnet\"");
        let report = compile_plan(&devnet, &catalog).unwrap_err();

        assert!(compile_plan(&named, &catalog).is_ok());
        assert!(report.diagnostics.iter().any(|finding| finding.message.contains("is for devnet")), "{report:?}");
        assert!(report.diagnostics.iter().any(|finding| finding.message.contains("is for mainnet")), "{report:?}");
    }

    #[test]
    fn the_plan_can_ask_for_its_instructions_alone() {
        let catalog = full_catalog();
        let options = |output: &str| {
            edit(
                PLAN,
                "\"priorityFeeLamports\": \"5000\"",
                &format!("\"priorityFeeLamports\": \"5000\", \"output\": \"{output}\""),
            )
        };

        assert_eq!(compile_plan(&options("instructions"), &catalog).unwrap().output, PlanOutput::Instructions);
        assert!(compile_plan(&options("bytes"), &catalog).is_err());
    }

    #[test]
    fn refuses_an_empty_plan_and_payers_in_an_intent() {
        let empty = r#"{ "spec": "intents@1", "kind": "plan", "payers": { "fee": "11111111111111111111111111111111" }, "intents": [] }"#;
        let report = compile_plan(empty, &full_catalog()).unwrap_err();
        assert_eq!(report.codes(), [Code::InvalidValue]);

        let own_payers = edit(
            PLAN,
            r#""memo": null
      }"#,
            r#""memo": null
      },
      "payers": { "fee": "11111111111111111111111111111111" }"#,
        );
        let report = compile_plan(&own_payers, &full_catalog()).unwrap_err();
        assert_eq!(report.codes(), [Code::UnknownKey]);
    }
}
