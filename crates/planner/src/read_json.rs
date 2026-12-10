//! A read's outputs as JSON, as an endpoint answers them and as the service returns them. An
//! integer is a decimal string in base units, an address is base58, and bytes are hex.

use serde_json::{Map, Value};

use sdp_intents_render::{Reader, Value as Read};
use sdp_intents_spec::{Interface, ValueType};

use crate::json::{base58, hex};
use crate::read::ReadAmount;
use crate::PlanError;

/// Each output of the interface, by name, in borsh and in order.
pub(crate) fn encode_outputs(interface: &Interface<'_>, outputs: &Map<String, Value>) -> Result<Vec<u8>, PlanError> {
    let encoded = interface.outputs()?.iter().zip(0u8..).map(|(output, index)| {
        let name = core::str::from_utf8(interface.text(output.name)?).map_err(|_| PlanError::ReadOutput(index))?;
        let value = outputs.get(name).ok_or(PlanError::ReadOutput(index))?;

        let encoded = match (output.optional(), value) {
            (true, Value::Null) => Some(vec![0]),
            (true, value) => encode(value, output.value_type()?).map(|value| [vec![1], value].concat()),
            (false, value) => encode(value, output.value_type()?),
        };

        encoded.ok_or(PlanError::ReadOutput(index))
    });

    Ok(encoded.collect::<Result<Vec<_>, _>>()?.concat())
}

/// Each output of the interface, by name, as JSON.
pub fn outputs_json(interface: &Interface<'_>, outputs: &[u8]) -> Result<Map<String, Value>, PlanError> {
    let mut reader = Reader(outputs);

    interface
        .outputs()?
        .iter()
        .map(|output| {
            let name = String::from_utf8_lossy(interface.text(output.name)?).into_owned();

            Ok((name, value_json(&reader.read(output.value_type()?, output.optional())?)))
        })
        .collect()
}

/// `outputs_json`, with each amount as Solana RPC gives a token amount: the base units, the mint's
/// decimals, and the decimal text.
pub fn outputs_with_amounts_json(
    interface: &Interface<'_>,
    outputs: &[u8],
    amounts: &[ReadAmount],
) -> Result<Map<String, Value>, PlanError> {
    let mut json = outputs_json(interface, outputs)?;
    let output_names = interface.outputs()?;

    for amount in amounts {
        let output = output_names.get(usize::from(amount.output)).ok_or(PlanError::ReadOutput(amount.output))?;
        let name = String::from_utf8_lossy(interface.text(output.name)?).into_owned();

        if let Some(Value::String(base_units)) = json.get(&name).cloned() {
            let decimal = sdp_intents_render::with_decimals(base_units.clone(), Some(amount.decimals));
            let rpc_form = serde_json::json!({
                "amount": base_units,
                "decimals": amount.decimals,
                "uiAmountString": decimal,
                "mint": base58(&amount.mint),
            });
            json.insert(name, rpc_form);
        }
    }

    Ok(json)
}

fn value_json(value: &Read<'_>) -> Value {
    match value {
        Read::Absent | Read::Unbound => Value::Null,
        Read::Unsigned(integer) => Value::String(integer.to_string()),
        Read::Signed(integer) => Value::String(integer.to_string()),
        Read::Bool(flag) => Value::Bool(*flag),
        Read::Address(address) => Value::String(base58(address)),
        Read::Text(text) => Value::String((*text).to_owned()),
        Read::Bytes(bytes) => Value::String(hex(bytes)),
        Read::List(items) => Value::Array(items.iter().map(value_json).collect()),
    }
}

/// A read states each integer as a decimal string, so a JSON number is refused.
fn encode(value: &Value, value_type: ValueType) -> Option<Vec<u8>> {
    let states_a_number = value.as_array().map_or(value.is_number(), |items| items.iter().any(Value::is_number));

    (!states_a_number).then(|| sdp_intents_compiler::borsh_from_json(value, value_type)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_spec::BaseType;

    fn of(base: BaseType, array: bool) -> ValueType {
        ValueType { base, array }
    }

    #[test]
    fn encodes_each_type_in_borsh() {
        let address = base58(&sdp_intents_spec::Address([7; 32]));

        assert_eq!(encode(&Value::from("258"), of(BaseType::U16, false)), Some(vec![2, 1]));
        assert_eq!(encode(&Value::from("-2"), of(BaseType::I16, false)), Some(vec![0xfe, 0xff]));
        assert_eq!(encode(&Value::Bool(true), of(BaseType::Bool, false)), Some(vec![1]));
        assert_eq!(encode(&Value::from(address.as_str()), of(BaseType::Address, false)), Some(vec![7; 32]));
        assert_eq!(encode(&serde_json::json!(["1", "2"]), of(BaseType::U8, true)), Some(vec![2, 0, 0, 0, 1, 2]));
        assert_eq!(encode(&Value::from("0a0b"), of(BaseType::Bytes, false)), Some(vec![2, 0, 0, 0, 10, 11]));
    }

    #[test]
    fn pins_the_borsh_of_each_fixture_value() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../fixtures/encoding/json-borsh.json")).unwrap();

        for case in cases {
            let base = (0..=u8::MAX)
                .filter_map(|code| BaseType::try_from(code).ok())
                .find(|base| format!("{base:?}") == case["type"])
                .unwrap();
            let expected = case["borsh"].get("planner").unwrap_or(&case["borsh"]).as_str();
            let encoded = encode(&case["value"], of(base, case["array"] == true)).map(|bytes| hex(&bytes));

            assert_eq!(encoded.as_deref(), expected, "{case}");
        }
    }

    #[test]
    fn refuses_a_value_outside_its_type() {
        assert_eq!(encode(&Value::from("256"), of(BaseType::U8, false)), None);
        assert_eq!(encode(&Value::from("-129"), of(BaseType::I8, false)), None);
        assert_eq!(encode(&Value::from(5), of(BaseType::U64, false)), None);
        assert_eq!(encode(&Value::from("abc"), of(BaseType::Address, false)), None);
    }
}
