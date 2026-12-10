//! A flow recipe (`DESIGN.md`, 4.19): steps that each name an interface, and the outcomes that end
//! the flow (`outcomes.rs`). A step input is a reference to the flow's own inputs or payers.

use sdp_intents_spec::wire::{DocumentRefV1, StepInputV1, StepV1, ValueRefV1};
use sdp_intents_spec::{BaseType, RecipeKind};

use super::recipe::Recipe;
use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::envelope::reported;
use crate::id::IdRange;
use crate::reader::{Node, Object};
use crate::reference::{parse_value, ValueText};
use crate::resolve::{read_implementation, read_interface};
use crate::scope::{Allowed, Field, Names};

impl<'c> Build<'c, '_> {
    /// `{ "steps": [ … ], "outcomes"?: { … } }`.
    pub(super) fn read_flow(&mut self, object: &mut Object<'_>) -> Option<Recipe> {
        let steps = object.required("steps", self.sink).and_then(|steps| steps.array(self.sink))?;
        let names: Vec<String> = steps
            .iter()
            .map(|step| step.value.get("name").and_then(|name| name.as_str()).unwrap_or_default().to_owned())
            .collect();

        if steps.is_empty() {
            self.sink.push(Diagnostic::new(Code::MissingKey, object.pointer(), "a flow has at least one step"));
        }

        // `progress` names a step by its name, so two steps cannot share one.
        names
            .iter()
            .enumerate()
            .filter(|(position, name)| names.iter().take(*position).any(|earlier| earlier == *name))
            .for_each(|(position, name)| {
                self.sink.push(Diagnostic::new(
                    Code::DuplicateName,
                    &format!("{}/steps/{position}/name", object.pointer()),
                    format!("another step is named `{name}`"),
                ));
            });

        steps.iter().for_each(|step| self.read_step(step));

        if let Some(outcomes) = object.field("outcomes") {
            self.read_outcomes(&outcomes);
        }

        Some(Recipe { kind: RecipeKind::Flow, url: Vec::new(), shielded: None })
    }

    fn read_step(&mut self, node: &Node<'_>) {
        let Some(mut object) = node.object(self.sink) else {
            return;
        };
        let pointer = object.pointer().to_owned();
        let name = object.required("name", self.sink).and_then(|name| name.str(self.sink).map(str::to_owned));
        let intent = object.required("intent", self.sink).and_then(|intent| self.read_step_intent(&intent));
        let recover = object.field("recover").and_then(|recover| self.read_step_intent(&recover));
        object.finish(self.sink);

        let (Some(name), Some(intent)) = (name, intent) else {
            return;
        };

        // A caller pins each implementation, because implementations of one interface can promise
        // different things, so a step and its recovery pin their own too.
        let unpinned = [("intent", Some(&intent)), ("recover", recover.as_ref())]
            .into_iter()
            .filter_map(|(key, intent)| Some((key, intent?)))
            .filter(|(_, intent)| intent.implementation.is_empty());

        for (key, _) in unpinned {
            self.sink.push(
                Diagnostic::new(Code::MissingKey, &format!("{pointer}/{key}"), "the step names no implementation")
                    .help("pin the implementation that the step runs, such as `\"implementation\": \"chewing.glass/system.token.transfer@^1\"`"),
            );
        }

        let recover = recover.unwrap_or_default();

        self.steps.push(StepV1 {
            name: self.pool.add(name.as_bytes()),
            interface: intent.interface,
            implementation: intent.implementation,
            inputs: intent.inputs,
            recover: recover.interface,
            recover_implementation: recover.implementation,
            recover_inputs: recover.inputs,
        });
    }

    /// `{ "interface": "…@^1", "implementation": "…@^1", "inputs": { … } }`. A step's intent pins its
    /// implementation. An optional input of the interface is optional.
    fn read_step_intent(&mut self, node: &Node<'_>) -> Option<StepIntent> {
        let mut object = node.object(self.sink)?;
        let interface = object.required("interface", self.sink).and_then(|node| {
            let found = read_interface(&node, self.catalog, self.sink)?;

            Some((found.interface, found.lowest))
        });
        let implementation = object.field("implementation");
        let inputs = object.required("inputs", self.sink);
        object.finish(self.sink);

        let (interface, lowest) = interface?;
        let implementation = match implementation {
            Some(node) => {
                let pinned = self.read_pinned_implementation(&node, interface)?;
                self.step_documents.push(StepCompiled { interface, implementation: pinned.compiled });

                pinned.reference
            }
            None => DocumentRefV1::default(),
        };
        let inputs = self.read_step_inputs(&inputs?, &interface.schema.inputs)?;

        Some(StepIntent {
            interface: DocumentRefV1 {
                id: sdp_intents_spec::wire::DocumentIdV1 { version: lowest, ..interface.document_id },
                name: self.pool.add(interface.id.name.as_bytes()),
            },
            implementation,
            inputs,
        })
    }

    fn read_pinned_implementation(
        &mut self,
        node: &Node<'_>,
        interface: &crate::interface::CompiledInterface,
    ) -> Option<Pinned<'c>> {
        let lowest = reported(IdRange::parse(node.str(self.sink)?), node, self.sink)?.lowest;
        let implementation = read_implementation(node, self.catalog, self.sink)?;
        let implements = implementation.implements;

        if implements.publisher != interface.document_id.publisher
            || implements.name_hash != interface.document_id.name_hash
        {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                format!("`{}` does not implement `{}`", implementation.id, interface.id),
            ));

            return None;
        }

        let finding = match implementation.own_inputs() {
            Ok(inputs) if inputs.is_empty() => None,
            Ok(_) => Some(
                Diagnostic::new(
                    Code::InvalidValue,
                    &node.pointer,
                    format!(
                        "`{}` declares inputs of its own, and a flow binds only its interface's inputs",
                        implementation.id
                    ),
                )
                .help("pin a version of the step's implementation that declares no `inputs`"),
            ),
            Err(error) => {
                Some(Diagnostic::new(Code::Internal, &node.pointer, format!("`{}`: {error}", implementation.id)))
            }
        };

        if let Some(finding) = finding {
            self.sink.push(finding);
            return None;
        }

        // The catalog's version stands for the range. The service refuses a later version above the
        // flow's tier, so a step publisher cannot raise it. A step is not a flow, so its kind fixes
        // its tier.
        let step_tier = sdp_intents_spec::Implementation::parse(&implementation.bytes)
            .and_then(|step| step.fixed_tier()?.ok_or(sdp_intents_spec::SpecError::BadRecipe));

        match step_tier {
            Ok(tier) => self.flow_tier = self.flow_tier.max(tier),
            Err(error) => {
                self.sink.push(Diagnostic::new(
                    Code::Internal,
                    &node.pointer,
                    format!("`{}` has no tier: {error}", implementation.id),
                ));
            }
        }

        Some(Pinned {
            reference: DocumentRefV1 {
                id: sdp_intents_spec::wire::DocumentIdV1 { version: lowest, ..implementation.document_id },
                name: self.pool.add(implementation.id.name.as_bytes()),
            },
            compiled: implementation,
        })
    }

    /// One value for each input of the step's interface, in its order.
    fn read_step_inputs(&mut self, node: &Node<'_>, fields: &[Field]) -> Option<sdp_intents_spec::wire::RangeV1> {
        let mut object = node.object(self.sink)?;
        let values: Vec<Option<StepInputV1>> = fields
            .iter()
            .map(|field| {
                let value = match object.field(&field.name) {
                    Some(value) => self.read_step_value(&value, field)?,
                    None if field.shape.optional => ValueRefV1::default(),
                    None => {
                        self.sink.push(Diagnostic::new(
                            Code::MissingKey,
                            object.pointer(),
                            format!("the step gives no value for the input `{}`", field.name),
                        ));

                        return None;
                    }
                };

                Some(StepInputV1 { name: self.pool.add(field.name.as_bytes()), value })
            })
            .collect();
        object.finish(self.sink);

        let values: Vec<StepInputV1> = values.into_iter().collect::<Option<_>>()?;
        let first = self.step_inputs.len();
        self.step_inputs.extend(values);

        self.range(first, self.step_inputs.len(), "step inputs")
    }

    /// A step input names one of the flow's inputs or payers, of the same type as the step's input.
    fn read_step_value(&mut self, node: &Node<'_>, field: &Field) -> Option<ValueRefV1> {
        let text = node.str(self.sink)?;

        let resolved = self.resolve_flow_reference(node, text)?;
        let (given, wanted) = (resolved.shape.value_type, field.shape.value_type);
        let compatible = given.array == wanted.array
            && (given.base == wanted.base || is_address(given.base) && is_address(wanted.base));

        if !compatible {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                format!(
                    "`{text}` is a `{}`, and the input `{}` is a `{}`",
                    crate::value_type::name(given.base),
                    field.name,
                    crate::value_type::name(wanted.base)
                ),
            ));

            return None;
        }

        Some(resolved.value)
    }

    /// A reference to the flow's inputs or payers. A flow has no accounts and no builder.
    pub(super) fn resolve_flow_reference(&mut self, node: &Node<'_>, text: &str) -> Option<crate::scope::Resolved> {
        let reference = match parse_value(text) {
            Ok(ValueText::Reference(reference)) => reference,
            Ok(ValueText::Literal(_)) => {
                self.sink.push(
                    Diagnostic::new(Code::InvalidValue, &node.pointer, "a flow value must be a reference")
                        .help("name one of the flow's inputs, such as `{inputs.amount}`"),
                );
                return None;
            }
            Err(reason) => {
                self.sink.push(Diagnostic::new(Code::BadTemplate, &node.pointer, reason));
                return None;
            }
        };
        let names = Names::new(self.schema, &[], Allowed { payers: true, accounts: false, builder: false });

        names.resolve(reference, &node.pointer, self.sink)
    }
}

/// A pinned implementation, as the step names it and as the catalog compiled it.
struct Pinned<'c> {
    reference: DocumentRefV1,
    compiled: &'c crate::CompiledImplementation,
}

/// The documents that a step or a recovery pins, in the order the flow reads them, so the compiled
/// flow can prove its guarantees from them.
pub(super) struct StepCompiled<'c> {
    pub(super) interface: &'c crate::interface::CompiledInterface,
    pub(super) implementation: &'c crate::CompiledImplementation,
}

#[derive(Default)]
struct StepIntent {
    interface: DocumentRefV1,
    implementation: DocumentRefV1,
    inputs: sdp_intents_spec::wire::RangeV1,
}

pub(super) fn is_address(base: BaseType) -> bool {
    matches!(base, BaseType::Address | BaseType::Mint)
}
