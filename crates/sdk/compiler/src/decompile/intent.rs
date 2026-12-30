use intents_spec::{Address, BaseType, Implementation, InputSchema, Intent, Interface, SpecError, ValueType};
use serde_json::{Map, Value};

use super::json::utf8;
use super::{document_name, DecompileError, Organizations};
use crate::encoding::base58;
use crate::encoding::to_hex;

/// The documents of an intent, as the registry holds them.
#[derive(Clone, Copy)]
pub struct IntentDocumentBytes<'d> {
    pub interface: &'d [u8],
    pub implementation: &'d [u8],
}

/// What the decompiler does with an input that holds a nested intent, whose own documents it does
/// not have.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NestedInputs {
    Refuse,
    Omit,
}

/// An intent as a plan request writes a nested intent: `interface` and `implementation` at their
/// exact versions, and `inputs` in base units.
pub fn decompile_intent(
    bytes: &[u8],
    documents: IntentDocumentBytes<'_>,
    organizations: &Organizations,
) -> Result<Value, DecompileError> {
    decompiled(bytes, documents, organizations, NestedInputs::Refuse)
}

/// The intent as `decompile_intent` writes it, without each input that holds a nested intent. A
/// reader that shows a landed text, such as a schedule, gets the other inputs. The result does not
/// compile again.
pub fn decompile_intent_without_nested(
    bytes: &[u8],
    documents: IntentDocumentBytes<'_>,
    organizations: &Organizations,
) -> Result<Value, DecompileError> {
    decompiled(bytes, documents, organizations, NestedInputs::Omit)
}

fn decompiled(
    bytes: &[u8],
    documents: IntentDocumentBytes<'_>,
    organizations: &Organizations,
    nested: NestedInputs,
) -> Result<Value, DecompileError> {
    let intent = Intent::parse(bytes)?;
    let interface = Interface::parse(documents.interface)?;
    let implementation = Implementation::parse(documents.implementation)?;

    let schema = InputSchema::new(interface, implementation);
    schema.check_intent(&intent)?;

    let inputs = schema
        .references()?
        .map(|reference| {
            let field = schema.field(reference)?;
            let input = field.declaration;
            let value_type = input.value_type()?;
            if nested == NestedInputs::Omit && matches!(value_type.base, BaseType::Intent | BaseType::StatedIntent) {
                return Ok(None);
            }

            let value = input_value(intent.input(field.position)?, value_type, input.optional())?;

            Ok(Some((utf8(schema.name(reference)?)?.to_owned(), value)))
        })
        .filter_map(Result::transpose)
        .collect::<Result<Map<_, _>, DecompileError>>()?;

    let exact = |id, name| -> Result<String, DecompileError> {
        Ok(format!("{}@{}", document_name(id, name, organizations)?, id.version))
    };

    Ok(Value::Object(Map::from_iter([
        ("interface".to_owned(), Value::from(exact(interface.id(), interface.name()?)?)),
        ("implementation".to_owned(), Value::from(exact(implementation.id(), implementation.name()?)?)),
        ("inputs".to_owned(), Value::Object(inputs)),
    ])))
}

/// One input's borsh as the JSON that `borsh.rs` encodes, which must use every byte.
pub(super) fn input_value(bytes: &[u8], value_type: ValueType, optional: bool) -> Result<Value, DecompileError> {
    let mut reader = Reader(bytes);
    let value = match optional {
        true if reader.take(1)? == [0] => Value::Null,
        _ => reader.value(value_type)?,
    };

    match reader.0.is_empty() {
        true => Ok(value),
        false => Err(DecompileError::Spec(SpecError::LengthMismatch)),
    }
}

struct Reader<'b>(&'b [u8]);

impl Reader<'_> {
    fn value(&mut self, value_type: ValueType) -> Result<Value, DecompileError> {
        if !value_type.array {
            return self.base(value_type.base);
        }

        let count = self.length()?;

        (0..count).map(|_| self.base(value_type.base)).collect::<Result<Vec<_>, _>>().map(Value::Array)
    }

    fn base(&mut self, base: BaseType) -> Result<Value, DecompileError> {
        match base {
            BaseType::Bool => match self.take(1)? {
                [0] => Ok(Value::Bool(false)),
                [1] => Ok(Value::Bool(true)),
                _ => Err(DecompileError::Spec(SpecError::BadCode)),
            },
            BaseType::Address | BaseType::Mint => Ok(Value::from(base58(&Address(self.array()?)))),
            BaseType::String => {
                let len = self.length()?;

                Ok(Value::from(utf8(self.take(len)?)?))
            }
            BaseType::Bytes => {
                let len = self.length()?;

                Ok(Value::from(to_hex(self.take(len)?)))
            }
            BaseType::Intent | BaseType::StatedIntent => Err(DecompileError::Unrepresentable("a nested intent input")),
            BaseType::U8 | BaseType::U16 | BaseType::U32 | BaseType::U64 | BaseType::U128 => {
                Ok(Value::from(u128::from_le_bytes(self.widened(base, 0)?).to_string()))
            }
            BaseType::I8 | BaseType::I16 | BaseType::I32 | BaseType::I64 | BaseType::I128 => {
                Ok(Value::from(i128::from_le_bytes(self.widened(base, 0xff)?).to_string()))
            }
        }
    }

    /// An integer of `base`'s width in 16 bytes. A signed integer fills with `negative_fill` when its
    /// top bit is set.
    fn widened(&mut self, base: BaseType, negative_fill: u8) -> Result<[u8; 16], DecompileError> {
        let bytes = self.take(base.integer_len().ok_or(SpecError::BadCode)?)?;
        let negative = negative_fill != 0 && bytes.last().is_some_and(|top| top & 0x80 != 0);
        let mut wide = [if negative { negative_fill } else { 0 }; 16];
        wide.get_mut(..bytes.len()).ok_or(SpecError::OutOfBounds)?.copy_from_slice(bytes);

        Ok(wide)
    }

    fn array(&mut self) -> Result<[u8; 32], DecompileError> {
        self.take(32)?.try_into().map_err(|_| DecompileError::Spec(SpecError::Truncated))
    }

    fn length(&mut self) -> Result<usize, DecompileError> {
        let bytes: [u8; 4] = self.take(4)?.try_into().map_err(|_| SpecError::Truncated)?;

        usize::try_from(u32::from_le_bytes(bytes)).map_err(|_| DecompileError::Spec(SpecError::OutOfBounds))
    }

    fn take(&mut self, len: usize) -> Result<&[u8], DecompileError> {
        let (taken, rest) = self.0.split_at_checked(len).ok_or(SpecError::Truncated)?;
        self.0 = rest;

        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::full_catalog;

    const TRANSFER: &str = r#"{
        "spec": "intents@1",
        "kind": "intent",
        "interface": "solana.org/token.transfer@^1",
        "implementation": "solana.org/splToken.transfer@^1",
        "inputs": {
            "from": "4Nd1mBQtrMJVYVfKf2PJy9NZUZdTAsp7D4xWLs4gDB4T",
            "to": "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin",
            "mint": "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
            "amount": "100000000",
            "memo": "rent"
        }
    }"#;

    fn decompiled(text: &str) -> Value {
        let catalog = full_catalog();
        let compiled = catalog.compile_intent(text).unwrap();
        let documents = IntentDocumentBytes {
            interface: &compiled.interface.bytes,
            implementation: &compiled.implementation.bytes,
        };
        let organizations = crate::test_support::organizations();

        decompile_intent(&compiled.bytes, documents, &organizations).unwrap()
    }

    #[test]
    fn names_exact_versions_and_compiles_to_the_same_bytes() {
        let value = decompiled(TRANSFER);

        assert_eq!(value["interface"], "solana.org/token.transfer@1.1.0");
        assert_eq!(value["implementation"], "solana.org/splToken.transfer@1.0.5");
        assert_eq!(value["inputs"]["amount"], "100000000");
        assert_eq!(value["inputs"]["memo"], "rent");

        let mut again = value;
        again["spec"] = Value::from("intents@1");
        again["kind"] = Value::from("intent");
        let catalog = full_catalog();

        assert_eq!(
            catalog.compile_intent(&again.to_string()).unwrap().bytes,
            catalog.compile_intent(TRANSFER).unwrap().bytes
        );
    }

    /// A schedule nests the action that it lets run. The history shows the action from the signed
    /// text, and reads the schedule's other inputs.
    #[test]
    fn leaves_out_a_nested_intent_when_asked() {
        let read = |path: &str| {
            std::fs::read_to_string(format!("{}/solana.org/compiled/{path}.json", crate::test_support::DEFINITIONS))
                .unwrap()
        };
        let mut catalog = full_catalog();
        catalog.compile_interface(&read("interfaces/guard/schedule")).unwrap();
        catalog.compile_implementation(&read("implementations/intents/guard/schedule")).unwrap();
        let mut transfer: Value = serde_json::from_str(TRANSFER).unwrap();
        transfer.as_object_mut().unwrap().retain(|key, _| !["spec", "kind"].contains(&key.as_str()));
        let scope = "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin";
        let schedule = serde_json::json!({
            "spec": "intents@1", "kind": "intent",
            "interface": "solana.org/guard.schedule@^2", "implementation": "solana.org/intents.guard.schedule@^3",
            "inputs": { "wallet": transfer["inputs"]["from"], "scope": scope, "action": transfer },
        });
        let compiled = catalog.compile_intent(&schedule.to_string()).unwrap();
        let documents = IntentDocumentBytes {
            interface: &compiled.interface.bytes,
            implementation: &compiled.implementation.bytes,
        };
        let organizations = crate::test_support::organizations();

        assert!(decompile_intent(&compiled.bytes, documents, &organizations).is_err());
        let value = decompile_intent_without_nested(&compiled.bytes, documents, &organizations).unwrap();
        assert_eq!(value["interface"], "solana.org/guard.schedule@2.0.0");
        assert_eq!(value["inputs"]["scope"], scope);
        assert!(value["inputs"].get("action").is_none());
    }

    #[test]
    fn an_absent_optional_input_is_null() {
        let value = decompiled(&TRANSFER.replace(r#""memo": "rent""#, r#""memo": null"#));

        assert_eq!(value["inputs"]["memo"], Value::Null);
    }

    #[test]
    fn reads_signed_integers_and_lists() {
        let negative = (-2i16).to_le_bytes();
        let list = [3u8, 0, 0, 0, 1, 0, 1];

        assert_eq!(input_value(&negative, ValueType { base: BaseType::I16, array: false }, false).unwrap(), "-2");
        assert_eq!(
            input_value(&list, ValueType { base: BaseType::Bool, array: true }, false).unwrap(),
            serde_json::json!([true, false, true])
        );
    }

    #[test]
    fn refuses_bytes_after_the_value() {
        let error = input_value(&[1, 0], ValueType { base: BaseType::U8, array: false }, false).unwrap_err();

        assert_eq!(error, DecompileError::Spec(SpecError::LengthMismatch));
    }
}
