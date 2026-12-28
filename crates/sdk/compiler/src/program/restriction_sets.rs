//! The named restriction sets of a program file, and the `restrictions` of each entry against them.
//!
//! The file states each set once, under `restrictions`. An entry names a set, adds to one with
//! `{ "use": <name>, ... }`, states its own object, or states `"notStated"`. An entry that states
//! nothing is `"notStated"`: no entry takes a set by default. The addition can add countries and
//! tighten an answer, and never loosen one. The resolved document always holds the key.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::diagnostic::{Code, Diagnostic};
use crate::reader::{list, Node, Sink};
use crate::restrictions::{json, read_additions, read_restrictions, Draft, Stated, NOT_STATED};

#[derive(Default)]
pub(super) struct RestrictionSets {
    sets: BTreeMap<String, Stated>,
}

impl RestrictionSets {
    /// The sets of the file's `restrictions` object. A set is a stated object.
    pub(super) fn read(value: Option<&Value>, sink: &mut Sink) -> Self {
        let Some(value) = value else { return Self::default() };
        let node = Node { value, pointer: "/restrictions".to_owned() };
        let entries = node.entries(sink).unwrap_or_default();

        let sets = entries.into_iter().filter_map(|(name, set)| match read_restrictions(&set, sink)? {
            Draft::Stated(stated) => Some((name.to_owned(), stated)),
            Draft::NotStated => {
                sink.push(Diagnostic::new(Code::InvalidValue, &set.pointer, "a named set states restrictions"));
                None
            }
        });

        Self { sets: sets.collect() }
    }

    /// The resolved `restrictions` of the entry at `pointer`, as the decompiler writes them.
    pub(super) fn resolve(&self, stated: Option<&Value>, pointer: &str, sink: &mut Sink) -> Option<Value> {
        let Some(value) = stated else { return Some(Value::from(NOT_STATED)) };
        let node = Node { value, pointer: format!("{pointer}/restrictions") };

        let draft = match value {
            Value::String(name) if name != NOT_STATED => Draft::Stated(self.named(name, &node.pointer, sink)?.clone()),
            Value::Object(object) if object.contains_key("use") => Draft::Stated(self.added(&node, sink)?),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) | Value::Object(_) => {
                read_restrictions(&node, sink)?
            }
        };

        Some(json(&draft))
    }

    fn named(&self, name: &str, pointer: &str, sink: &mut Sink) -> Option<&Stated> {
        let set = self.sets.get(name);

        if set.is_none() {
            let names: Vec<&String> = self.sets.keys().collect();
            let message = format!("the program file states no restriction set `{name}`");
            let help = match names.is_empty() {
                true => format!("state the set under the file's `restrictions`, or write `\"{NOT_STATED}\"`"),
                false => format!("the sets are {}", list(&names)),
            };
            sink.push(Diagnostic::new(Code::UnknownReference, pointer, message).help(help));
        }

        set
    }

    /// `{ "use": <name>, ... }`: the named set with the countries and the answers that it adds.
    fn added(&self, node: &Node<'_>, sink: &mut Sink) -> Option<Stated> {
        let mut object = node.object(sink)?;
        let name = object.required("use", sink)?.str(sink)?;
        let additions = read_additions(&mut object, sink);
        object.finish(sink);

        let set = self.named(name, &format!("{}/use", node.pointer), sink)?.clone();

        set.with(additions?)
            .map_err(|key| {
                let message = format!("`{key}` would loosen the restrictions of the set `{name}`");
                sink.push(
                    Diagnostic::new(Code::InvalidValue, &format!("{}/{key}", node.pointer), message)
                        .help("an addition can only tighten an answer; state an object of its own instead"),
                );
            })
            .ok()
    }
}
