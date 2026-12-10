//! A program address, for `@sdp/intents-verifier`'s `programAddress`. A page derives an account's
//! address itself, such as a Pump.fun coin's bonding curve, so it reads the account that the program
//! uses and not one that a service names. The input is JSON: `{ "program": base58, "seeds": [base64] }`.

use base64::Engine as _;
use serde_json::{json, Value};

use sdp_intents_planner::json::{base58, from_base58};

/// `{ "address": base58 }`, or `{ "error": { code, message } }`.
pub fn program_address_json_answer(input: &[u8]) -> Value {
    let Some(parsed) = serde_json::from_slice::<Value>(input).ok() else { return error("the input is not JSON") };
    let Some(program) = parsed.get("program").and_then(Value::as_str).and_then(from_base58) else {
        return error("`program` is a base58 address");
    };
    let decode =
        |seed: &Value| seed.as_str().and_then(|text| base64::engine::general_purpose::STANDARD.decode(text).ok());
    let Some(seeds) =
        parsed.get("seeds").and_then(Value::as_array).map(|seeds| seeds.iter().map(decode).collect::<Option<Vec<_>>>())
    else {
        return error("`seeds` is an array of base64 strings");
    };
    let Some(seeds) = seeds else { return error("a seed is not base64") };
    let seeds: Vec<&[u8]> = seeds.iter().map(Vec::as_slice).collect();

    match sdp_intents_engine::find_program_address(&seeds, &program) {
        Some(address) => json!({ "address": base58(&address) }),
        None => error("the seeds have no program address"),
    }
}

fn error(message: &str) -> Value {
    json!({ "error": { "code": "badSeeds", "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer is the address that the engine derives for the same seeds.
    #[test]
    fn derives_the_engines_address() {
        let program = sdp_intents_spec::Address([7; 32]);
        let expected = sdp_intents_engine::find_program_address(&[b"bonding-curve", &[9; 32]], &program).unwrap();
        let seed = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let input = json!({ "program": base58(&program), "seeds": [seed(b"bonding-curve"), seed(&[9; 32])] });

        assert_eq!(program_address_json_answer(input.to_string().as_bytes())["address"], base58(&expected));
        assert_eq!(program_address_json_answer(b"{}")["error"]["code"], "badSeeds");
    }
}
