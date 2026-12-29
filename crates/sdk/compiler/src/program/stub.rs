//! The starter entries that `intents init` writes: one per instruction of the IDL, keyed by the
//! instruction's name in lowerCamel, and calling `<idl>.<instruction>`. An instruction with display
//! text gets no `message`, so the compiler reads the text from the IDL on every run. Any other gets a
//! `TODO:` stub, which prints every input of its generated interface.

use serde_json::{json, Map, Value};

use super::generated;
use super::idl::Idl;
use super::{camel, Entry};

/// The prefix of a stub message. `compile --check` warns on it, and `plan` refuses it.
pub const STUB_PREFIX: &str = "TODO:";

pub struct Stub {
    /// The `<idl>.<instruction>` that the entry calls.
    pub instruction: String,
    pub key: String,
    pub entry: Value,
}

/// The program's address, and a stub for each instruction of the IDL, in IDL order.
pub struct Stubs {
    pub program: String,
    pub stubs: Vec<Stub>,
}

/// The stubs of the IDL that the program file names `name` in `idls`.
pub fn stubs(idl: &str, name: &str) -> Result<Stubs, String> {
    let idl = Idl::parse(idl)?;
    let stubs = idl
        .instructions
        .iter()
        .map(|instruction| {
            let inputs = generated::inputs(instruction, &Entry::empty(&instruction.name));
            let printed: Vec<String> = inputs.iter().map(|input| format!("{{inputs.{}}}", input.name)).collect();
            let message = format!("{STUB_PREFIX} describe what {} does with {}", instruction.name, printed.join(" "));
            let reference = format!("{name}.{}", instruction.name);
            let mut entry = Map::new();
            entry.insert("instruction".into(), Value::from(reference.clone()));
            if instruction.message.is_none() {
                entry.insert("message".into(), Value::from(message.trim_end()));
            }

            entry.insert("postConditions".into(), json!([]));
            Stub { instruction: reference, key: camel(&instruction.name), entry: Value::Object(entry) }
        })
        .collect();

    Ok(Stubs { program: idl.program, stubs })
}
