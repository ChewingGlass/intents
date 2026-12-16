//! An action's `examples`: the values that a person types, and the sentence that the display renders
//! with them. The typing harness of `packages/intents-command` types the command of each example key
//! by key. `examples` is definitions metadata, and no document holds it.
//!
//! An example's `inputs` names every input that the display places and every bound, by the value a
//! person types: `0.001` for an amount, `SOL` for a mint, a label or an address. `outputs` names each
//! output that the display places, or that a read reports for a unit. `implementation` picks the
//! implementation that the harness answers with, the first approved one when it is left out.
//!
//! The sentence is the display with each value as the example writes it, a list joined by ", ", and
//! an address in its short form, such as `9WzD…AWWM`.

use serde_json::{Map, Value};

use super::grammar::split;
use super::model::{Interface, Role};
use super::text::{is_address, raw_text_finding};
use crate::diagnostic::{Code, Diagnostic};

const KEYS: [&str; 4] = ["inputs", "outputs", "implementation", "sentence"];

fn wrong(pointer: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(Code::WrongExample, pointer, message)
}

pub(super) fn findings(interface: &Interface<'_>) -> Vec<Diagnostic> {
    let examples = interface.value.get("examples");

    match (examples.and_then(Value::as_array), interface.read) {
        (Some(_), true) => vec![wrong("/examples", "a read takes no examples").at_key().help("remove `examples`")],
        (Some(examples), false) if !examples.is_empty() => examples
            .iter()
            .enumerate()
            .flat_map(|(index, example)| Example::check(interface, example, &format!("/examples/{index}")))
            .collect(),
        (None, _) if examples.is_some() => vec![wrong("/examples", "`examples` is not a list")],
        (Some(_) | None, _) if interface.is_action() => vec![Diagnostic::new(
            Code::MissingExamples,
            "/id",
            "the action has no `examples`",
        )
        .help(
            "add `\"examples\": [{ \"inputs\": { ... }, \"sentence\": \"...\" }]`, the values that a person types and \
             the sentence that the display renders with them",
        )],
        (Some(_) | None, _) => Vec::new(),
    }
}

/// The text of an example's value, as the sentence shows it.
fn shown(value: &Value) -> Option<String> {
    let one = |value: &Value| {
        value.as_str().map(|text| match is_address(text) {
            true => format!(
                "{}…{}",
                text.get(..4).unwrap_or_default(),
                text.get(text.len().saturating_sub(4)..).unwrap_or_default()
            ),
            false => text.to_owned(),
        })
    };

    match value {
        Value::Array(items) => items.iter().map(one).collect::<Option<Vec<_>>>().map(|items| items.join(", ")),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Object(_) => one(value),
    }
}

struct Example<'e> {
    pointer: &'e str,
    inputs: &'e Map<String, Value>,
    outputs: Option<&'e Map<String, Value>>,
    found: Vec<Diagnostic>,
}

impl<'e> Example<'e> {
    fn check(interface: &Interface<'_>, example: &'e Value, pointer: &'e str) -> Vec<Diagnostic> {
        let Some(object) = example.as_object() else { return vec![wrong(pointer, "an example is an object")] };
        let unknown = object.keys().filter(|key| !KEYS.contains(&key.as_str())).map(|key| {
            wrong(&format!("{pointer}/{key}"), format!("unknown key `{key}`"))
                .at_key()
                .help(format!("expected one of {}", KEYS.join(", ")))
        });
        let mut found: Vec<Diagnostic> = unknown.collect();
        let Some(inputs) = object.get("inputs").and_then(Value::as_object) else {
            found.push(wrong(pointer, "the example has no `inputs` object"));
            return found;
        };

        let mut example = Example { pointer, inputs, outputs: object.get("outputs").and_then(Value::as_object), found };
        example.check_inputs(interface);
        example.check_outputs(interface);
        example.check_implementation(interface, object.get("implementation"));
        example.check_sentence(interface, object.get("sentence"));

        example.found
    }

    fn check_inputs(&mut self, interface: &Interface<'_>) {
        for (name, value) in self.inputs {
            let pointer = format!("{}/inputs/{name}", self.pointer);
            let role = interface.input(name).map(|input| input.role());

            match role {
                None => self.found.push(wrong(&pointer, format!("the interface has no input `{name}`")).at_key()),
                Some(Role::NewKey) => self.found.push(
                    wrong(&pointer, format!("the wallet makes a fresh key for `{name}`")).at_key().help("remove it"),
                ),
                Some(_) if shown(value).is_none() => {
                    self.found.push(wrong(&pointer, "a value is a string, or a list of strings"));
                }
                Some(_) => {}
            }
        }

        let placed = placed(interface, "inputs");
        let bounds = interface.bounds();
        let stated = interface.inputs.iter().filter(|input| input.role() == Role::Stated && !input.scope_fills());
        let needed = interface
            .inputs
            .iter()
            .filter(|input| placed.contains(&input.name) || bounds.iter().any(|bound| bound.name == input.name))
            .chain(stated)
            .map(|input| input.name);
        let missing: Vec<&str> = needed.filter(|name| !self.inputs.contains_key(*name)).collect();

        if let Some(name) = missing.first() {
            let message = format!("the example gives no value for the input `{name}`");
            self.found.push(wrong(&format!("{}/inputs", self.pointer), message).help(
                "give each input that the display places, each input that the person states, and each bound a value",
            ));
        }
    }

    fn check_outputs(&mut self, interface: &Interface<'_>) {
        let given = self.outputs.into_iter().flatten();
        let unknown: Vec<&String> = given
            .filter(|(name, _)| !interface.outputs.iter().any(|output| output.name == name.as_str()))
            .map(|(name, _)| name)
            .collect();

        for name in unknown {
            self.found.push(
                wrong(&format!("{}/outputs/{name}", self.pointer), format!("the interface has no output `{name}`"))
                    .at_key(),
            );
        }

        let placed = placed(interface, "outputs");
        if let Some(name) = placed.iter().find(|name| !self.outputs.is_some_and(|outputs| outputs.contains_key(**name)))
        {
            self.found.push(wrong(self.pointer, format!("the example gives no value for the output `{name}`")).help(
                "give `\"outputs\": { ... }` a value for each output that the display places, such as `\"shareMint\": \"Kamino USDC shares\"`",
            ));
        }
    }

    fn check_implementation(&mut self, interface: &Interface<'_>, implementation: Option<&Value>) {
        let Some(implementation) = implementation else { return };
        let pointer = format!("{}/implementation", self.pointer);

        if !implementation.as_str().is_some_and(|id| interface.approvals().contains(&id)) {
            self.found.push(wrong(&pointer, "the example names no implementation that the interface approves"));
        }
    }

    fn check_sentence(&mut self, interface: &Interface<'_>, sentence: Option<&Value>) {
        let pointer = format!("{}/sentence", self.pointer);
        let Some(sentence) = sentence.and_then(Value::as_str) else {
            self.found.push(
                wrong(self.pointer, "the example has no `sentence`")
                    .help("write the display with the example's values"),
            );
            return;
        };

        if let Some(rendered) = self.rendered(interface) {
            if rendered != sentence {
                self.found.push(wrong(&pointer, format!("the display renders `{rendered}` with these values")));
            }
        }

        let names: Vec<&str> = interface
            .inputs
            .iter()
            .map(|input| input.name)
            .chain(interface.outputs.iter().map(|output| output.name))
            .collect();
        self.found.extend(raw_text_finding(sentence, &pointer, &names));
    }

    /// The display with each value of the example. `None` when a value is missing, which
    /// `check_inputs` and `check_outputs` report.
    fn rendered(&self, interface: &Interface<'_>) -> Option<String> {
        split(interface.display)
            .into_iter()
            .map(|(text, reference)| {
                let value = match reference {
                    None => return Some(text.to_owned()),
                    Some(("inputs", name)) => self.inputs.get(name),
                    Some((_, name)) => self.outputs.and_then(|outputs| outputs.get(name)),
                };

                Some(format!("{text}{}", shown(value?)?))
            })
            .collect()
    }
}

/// The inputs or the outputs that the display places, by name.
fn placed<'v>(interface: &Interface<'v>, kind: &str) -> Vec<&'v str> {
    split(interface.display)
        .into_iter()
        .filter_map(|(_, reference)| reference.filter(|(of, _)| *of == kind))
        .map(|(_, name)| name)
        .collect()
}
