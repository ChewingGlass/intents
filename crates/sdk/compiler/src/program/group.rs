//! Reads an interface group file: `organization` and an `interfaces` map keyed by name, with the
//! entry rules of a program file. Each entry is an interface document with the id
//! `<organization>/<key>` and the version that it states.

use serde_json::{Map, Value};

use super::{raw_entries, ResolvedDocument};
use crate::diagnostic::{Code, Diagnostic, Report};
use crate::envelope::parse_json;
use crate::reader::Sink;

pub fn resolve_interface_group(text: &str) -> Result<Vec<ResolvedDocument>, Report> {
    let value = parse_json(text)?;
    let mut sink = Sink::default();
    let (Some(organization), Some(map)) = (value.get("organization").and_then(Value::as_str), value.get("interfaces"))
    else {
        sink.push(Diagnostic::new(Code::MissingKey, "", "an interface group needs `organization` and `interfaces`"));
        return sink.into_result(None);
    };

    let entries = raw_entries(map, "/interfaces", &mut sink);
    let documents = entries
        .into_iter()
        .map(|raw| {
            let mut document = Map::new();
            document.insert("spec".into(), Value::from("intents@1"));
            document.insert("kind".into(), Value::from("interface"));
            document.insert("id".into(), Value::from(format!("{organization}/{}", raw.key)));
            document.extend(raw.object.clone());

            ResolvedDocument {
                value: Value::Object(document),
                pointer: raw.pointer,
                written: raw.object.keys().cloned().collect(),
            }
        })
        .collect();

    sink.into_result(Some(documents))
}
