//! The inputs that a read binds, as an interface's read and an implementation's read binding state
//! them: `{ "amount": "{inputs.amount}", "slippageBps": "50" }`.

use sdp_intents_spec::wire::{LiteralV1, ReadInputV1, ValueRefV1};
use sdp_intents_spec::{InputTable, ValueSource, ValueType};

use crate::diagnostic::{Code, Diagnostic};
use crate::reader::{Node, Sink};
use crate::reference::{parse_value, ValueText};
use crate::scope::{Field, Names};
use crate::spans::escape_pointer;
use crate::writer::Pool;

/// The literals table that a bound literal joins. An implementation also keeps the value of each
/// literal, which a compute node reuses, so it passes `values`.
pub(crate) struct LiteralSink<'t> {
    pub(crate) table: &'t mut Vec<LiteralV1>,
    pub(crate) values: Option<&'t mut Vec<Option<u128>>>,
}

/// What a bound value can name, and the tables that it writes to.
pub(crate) struct Binder<'b> {
    pub(crate) names: &'b Names<'b>,
    pub(crate) allowed: &'b [InputTable],
    pub(crate) pool: &'b mut Pool,
    pub(crate) literals: LiteralSink<'b>,
    pub(crate) sink: &'b mut Sink,
}

impl Binder<'_> {
    /// Each key names one of `fields`, and each value is a bound value of that field's type.
    pub(crate) fn read_inputs(&mut self, node: &Node<'_>, fields: &[Field]) -> Vec<ReadInputV1> {
        let Some(map) = node.value.as_object() else {
            self.sink.push(Diagnostic::new(Code::WrongType, &node.pointer, "expected an object"));
            return Vec::new();
        };

        map.iter()
            .filter_map(|(key, value)| {
                let entry = Node { value, pointer: format!("{}/{}", node.pointer, escape_pointer(key)) };
                let Some(field) = fields.iter().find(|field| field.name == *key) else {
                    let finding = format!("the read has no input `{key}` that this binding can bind");
                    self.sink.push(Diagnostic::new(Code::UnknownReference, &entry.pointer, finding).at_key());
                    return None;
                };

                let value = self.bound_value(&entry, field.shape.value_type)?;

                Some(ReadInputV1 { name: self.pool.add(key.as_bytes()), value })
            })
            .collect()
    }

    /// An input of an `allowed` table of type `value_type`, or a literal of that type.
    pub(crate) fn bound_value(&mut self, node: &Node<'_>, value_type: ValueType) -> Option<ValueRefV1> {
        let text = match node.value.as_str() {
            Some(text) => parse_value(text),
            None => Ok(ValueText::Literal(String::new())),
        };

        match text {
            Ok(ValueText::Reference(reference)) => {
                let resolved = self.names.resolve(reference, &node.pointer, self.sink)?;
                let table = ValueSource::try_from(resolved.value.source).ok().and_then(ValueSource::input_table);
                let allowed = table.is_some_and(|table| self.allowed.contains(&table));

                if !allowed || resolved.shape.value_type != value_type {
                    self.sink.push(Diagnostic::new(
                        Code::InvalidValue,
                        &node.pointer,
                        "the value names an input of the same type, or is a literal",
                    ));
                    return None;
                }

                Some(resolved.value)
            }
            Ok(ValueText::Literal(_)) => self.literal(node, value_type),
            Err(reason) => {
                self.sink.push(Diagnostic::new(Code::BadTemplate, &node.pointer, reason));
                None
            }
        }
    }

    fn literal(&mut self, node: &Node<'_>, value_type: ValueType) -> Option<ValueRefV1> {
        let bytes = crate::borsh::encode(node, value_type, self.sink)?;
        let index = crate::limits::fit_u8(self.literals.table.len(), &node.pointer, "literals", self.sink)?;
        self.literals.table.push(LiteralV1 { value_type: value_type.into(), bytes: self.pool.add(&bytes) });

        if let Some(values) = self.literals.values.as_mut() {
            values.push(None);
        }

        Some(ValueRefV1 { source: ValueSource::Literal.into(), index })
    }
}
