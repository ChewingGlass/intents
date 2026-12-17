//! Moves an explicit static recipe of several instructions to a composition entry.
//!
//! Each instruction shrinks on its own, against the IDL of its program, with the whole account
//! table beside it. An input binds the slot of the first call that takes it. A later call names the
//! input in an account override. The composition must plan the same instructions as the explicit
//! document, or the shrink fails.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use super::equivalence::planned_instructions;
use super::idl::{FieldType, Idl};
use super::shrink::{shrink_with, FlagMatch, ShrinkTarget, DROPPED_KEYS};
use super::{camel, resolve_program, IdlTexts, ProgramText};
use crate::catalog::Catalog;

/// The IDLs and the program file settings of a composition's trial resolution.
pub struct CompositionTarget<'t> {
    pub idls: &'t IdlTexts,
    pub organization: &'t str,
    pub program_name: &'t str,
}

/// The composition entry of `document`.
pub fn shrink_composition(
    document: &Value,
    target: &CompositionTarget<'_>,
    catalog: &Catalog,
) -> Result<Value, String> {
    let calls = document.pointer("/recipe/instructions").and_then(Value::as_array).ok_or("not a static recipe")?;
    let passed: Map<String, Value> = document
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| !DROPPED_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();

    if Value::Object(passed.clone()).to_string().contains("{accounts.") {
        return Err("a key outside the recipe names an account of the table".into());
    }

    let programs = programs(target.idls)?;
    let expected = planned_instructions(document, catalog);
    let attempt = |flags: FlagMatch| -> Result<Value, String> {
        let mut assembly = Assembly { flags, calls: Vec::new(), inputs: Map::new() };
        for call in calls {
            assembly.add(document, call, &programs, target, catalog)?;
        }

        let mut entry = Map::new();
        entry.insert("instructions".into(), Value::Array(assembly.calls));
        entry.insert("inputs".into(), Value::Object(assembly.inputs));
        entry.extend(passed.clone());

        match trial(&entry, target, catalog).as_ref().and_then(|value| planned_instructions(value, catalog)) {
            planned if planned == expected => Ok(Value::Object(entry)),
            _ => Err("the composition plans other instructions".into()),
        }
    };

    attempt(FlagMatch::Within).or_else(|_| attempt(FlagMatch::Exact))
}

/// An IDL of the target, by the program that it describes.
struct ProgramIdl<'t> {
    name: Option<&'t str>,
    text: &'t str,
}

fn programs(idls: &IdlTexts) -> Result<BTreeMap<String, ProgramIdl<'_>>, String> {
    let main = idls.main.as_deref().map(|text| (None, text));
    let named = idls.named.iter().map(|(name, text)| (Some(name.as_str()), text.as_str()));

    main.into_iter()
        .chain(named)
        .map(|(name, text)| Ok((Idl::parse(text)?.program, ProgramIdl { name, text })))
        .collect()
}

/// The calls of a composition. A call states only the flags that its instruction needs when
/// `flags` is [`FlagMatch::Within`], and every flag of the table when it is exact.
struct Assembly {
    flags: FlagMatch,
    calls: Vec<Value>,
    inputs: Map<String, Value>,
}

impl Assembly {
    fn add(
        &mut self,
        document: &Value,
        call: &Value,
        programs: &BTreeMap<String, ProgramIdl<'_>>,
        target: &CompositionTarget<'_>,
        catalog: &Catalog,
    ) -> Result<(), String> {
        let program = call.get("program").and_then(Value::as_str).unwrap_or_default();
        let idl = programs.get(program).ok_or_else(|| format!("no IDL of program {program}"))?;
        let single = json!({
            "implements": document.get("implements"),
            "message": document.get("message"),
            "recipe": { "kind": "static", "accounts": document.pointer("/recipe/accounts"), "instructions": [call] },
        });
        let single_target =
            ShrinkTarget { idl: idl.text, organization: target.organization, program_name: target.program_name };
        let at = self.calls.len().saturating_add(1);
        let shrunk =
            shrink_with(&single, &single_target, self.flags, catalog).map_err(|error| format!("call {at}: {error}"))?;
        let label = self.label(&shrunk.instruction);

        let mut accounts = shrunk.entry.get("accounts").and_then(Value::as_object).cloned().unwrap_or_default();
        let mut data = shrunk.entry.get("data").cloned();
        let bindings = shrunk.entry.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
        for (input, slot) in bindings {
            let slot = slot.as_str().unwrap_or_default();
            match (self.inputs.contains_key(&input), slot.strip_prefix("accounts.")) {
                (false, _) => drop(self.inputs.insert(input, Value::from(format!("instructions.{label}.{slot}")))),
                (true, Some(account)) => {
                    let reference = Value::from(format!("{{inputs.{input}}}"));
                    let merged = match accounts.remove(account) {
                        Some(Value::Object(mut fields)) => {
                            fields.insert("address".into(), reference);
                            Value::Object(fields)
                        }
                        Some(_) | None => reference,
                    };
                    accounts.insert(account.to_owned(), merged);
                }
                (true, None) => {
                    let path = slot.strip_prefix("data.").unwrap_or(slot);
                    let segment = input_segment(idl.text, &shrunk.instruction, path, &input)?;
                    let fields = data.get_or_insert_with(|| Value::Object(Map::new()));
                    fields.as_object_mut().ok_or("the data does not bind its fields")?.insert(path.to_owned(), segment);
                }
            }
        }

        let fields = [
            ("label", Some(Value::from(label))),
            ("idl", idl.name.map(Value::from)),
            ("name", Some(Value::from(shrunk.instruction))),
        ];
        let mut written: Map<String, Value> =
            fields.into_iter().filter_map(|(key, value)| Some((key.to_owned(), value?))).collect();
        if !accounts.is_empty() {
            written.insert("accounts".into(), Value::Object(accounts));
        }

        let remaining = shrunk.entry.get("remainingAccounts").cloned();
        written.extend(remaining.map(|remaining| ("remainingAccounts".to_owned(), remaining)));
        written.extend(data.map(|data| ("data".to_owned(), data)));
        self.calls.push(Value::Object(written));

        Ok(())
    }

    /// The instruction name in lowerCamel, with a number after it when an earlier call has it.
    fn label(&self, instruction: &str) -> String {
        let base = camel(instruction);
        let taken =
            |label: &str| self.calls.iter().any(|call| call.get("label").and_then(Value::as_str) == Some(label));

        (1..)
            .map(|at| if at == 1 { base.clone() } else { format!("{base}{at}") })
            .find(|label| !taken(label))
            .unwrap_or(base)
    }
}

/// The segment that writes an input which an earlier call binds into the field at `path`.
fn input_segment(idl: &str, instruction: &str, path: &str, input: &str) -> Result<Value, String> {
    let idl = Idl::parse(idl)?;
    let field = idl
        .instructions
        .iter()
        .filter(|candidate| candidate.name == instruction)
        .flat_map(|candidate| &candidate.data)
        .find(|field| field.path == path)
        .ok_or_else(|| format!("no field `{path}`"))?;
    let encoding = Some(&field.field_type)
        .filter(|field_type| !matches!(field_type, FieldType::Option(_)))
        .and_then(FieldType::encoding)
        .ok_or_else(|| format!("two calls take the input `{input}`, and `{path}` has no encoding"))?;

    Ok(json!({ "value": format!("{{inputs.{input}}}"), "encoding": encoding }))
}

fn trial(entry: &Map<String, Value>, target: &CompositionTarget<'_>, catalog: &Catalog) -> Option<Value> {
    let program = json!({
        "organization": target.organization,
        "programName": target.program_name,
        "cluster": "mainnet",
        "implementations": { "composition": entry },
    });
    let text = program.to_string();
    let resolved = resolve_program(ProgramText { text: &text, path: None }, target.idls, catalog);

    resolved.ok().and_then(|documents| documents.into_iter().last()).map(|document| document.value)
}
