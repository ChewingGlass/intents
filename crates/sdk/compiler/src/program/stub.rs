//! The starter entries that `intents init` writes: one per instruction of the IDL. An instruction
//! with display text gets no `message`, so the compiler reads the text from the IDL on every run.
//! Any other gets a `TODO:` stub, which prints every input of its generated interface.

use serde_json::{json, Map, Value};

use super::generated;
use super::idl::Idl;
use super::Entry;

/// The prefix of a stub message. `compile --check` warns on it, and `plan` refuses it.
pub const STUB_PREFIX: &str = "TODO:";

pub struct Stub {
    pub instruction: String,
    pub entry: Value,
}

/// The program's address, and a stub for each instruction of the IDL, in IDL order.
pub struct Stubs {
    pub program: String,
    pub stubs: Vec<Stub>,
}

pub fn stubs(idl: &str) -> Result<Stubs, String> {
    let idl = Idl::parse(idl)?;
    let stubs = idl
        .instructions
        .iter()
        .map(|instruction| {
            let inputs = generated::inputs(instruction, &Entry::empty(&instruction.name));
            let printed: Vec<String> = inputs.iter().map(|input| format!("{{inputs.{}}}", input.name)).collect();
            let message = format!("{STUB_PREFIX} describe what {} does with {}", instruction.name, printed.join(" "));
            let mut entry = Map::new();
            if instruction.message.is_none() {
                entry.insert("message".into(), Value::from(message.trim_end()));
            }

            entry.insert("postConditions".into(), json!([]));
            Stub { instruction: instruction.name.clone(), entry: Value::Object(entry) }
        })
        .collect();

    Ok(Stubs { program: idl.program, stubs })
}
