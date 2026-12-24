use intents_spec::Circuit;
use serde_json::Value;

use super::json::{sparse_object, utf8};
use super::{document_name, DecompileError, Organizations};
use crate::circuit::{PROOF_SYSTEMS, PROTOCOLS};
use crate::encoding::to_hex;
use crate::envelope::SPEC;
use crate::reader::name_of;

pub fn decompile_circuit(bytes: &[u8], organizations: &Organizations) -> Result<Value, DecompileError> {
    let circuit = Circuit::parse(bytes)?;
    let protocol = circuit.protocol()?;
    let proof_system = circuit.proof_system()?;
    let sources: Vec<Value> = circuit
        .sources()?
        .iter()
        .map(|source| utf8(circuit.text(*source)?).map(Value::from))
        .collect::<Result<_, _>>()?;

    Ok(sparse_object([
        ("spec", Some(Value::from(SPEC))),
        ("kind", Some(Value::from("circuit"))),
        ("id", Some(Value::from(document_name(circuit.id(), circuit.name()?, organizations)?))),
        ("version", Some(Value::from(circuit.id().version.to_string()))),
        ("protocol", name_of(&PROTOCOLS, &protocol).map(Value::from)),
        ("proofSystem", name_of(&PROOF_SYSTEMS, &proof_system).map(Value::from)),
        ("provingKeys", Some(Value::from(to_hex(circuit.proving_keys())))),
        ("module", circuit.module().map(|module| Value::from(to_hex(module)))),
        ("sources", Some(Value::Array(sources))),
    ]))
}
