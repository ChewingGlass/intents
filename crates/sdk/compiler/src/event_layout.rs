//! The borsh layout of an Anchor event, as an implementation's `events` states it:
//! `{ "<Name>": { "program": "…", "fields": [["name", "type"], …] } }`. A type is a scalar name,
//! such as `"u64"` or `"address"`.

use sha2::{Digest, Sha256};

use intents_spec::layout::EventFields;
use intents_spec::wire::{EventFieldV1, EventTypeV1, EventV1};
use intents_spec::{BaseType, Range, ValueRef};

use crate::diagnostic::{Code, Diagnostic};
use crate::reader::{list, Node, Sink};
use crate::reference::is_name;
use crate::value_type::BASE_TYPE_NAMES;
use crate::writer::Pool;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventLayout {
    pub name: String,
    pub program: ValueRef,
    pub discriminator: [u8; 8],
    pub fields: Vec<EventField>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventField {
    pub name: String,
    pub base: BaseType,
}

/// The tables of every event layout, which the document holds in its landed part.
#[derive(Debug, Default)]
pub struct EventTables {
    pub events: Vec<EventV1>,
    pub fields: Vec<EventFieldV1>,
    pub types: Vec<EventTypeV1>,
}

/// Anchor's event discriminator: the first 8 bytes of SHA-256 of `event:<Name>`.
pub fn discriminator(name: &str) -> [u8; 8] {
    let digest = Sha256::digest(format!("event:{name}").as_bytes());
    let mut discriminator = [0u8; 8];
    discriminator.copy_from_slice(digest.get(..8).unwrap_or_default());

    discriminator
}

impl EventLayout {
    /// The type of the field that `name` names.
    pub fn field_type(&self, name: &str) -> Result<BaseType, String> {
        let field = self.fields.iter().find(|field| field.name == name);

        field.map(|field| field.base).ok_or_else(|| {
            let known: Vec<&str> = self.fields.iter().map(|field| field.name.as_str()).collect();

            format!("`{name}` names no field of `{}`, whose fields are {}", self.name, list(&known))
        })
    }
}

/// `"fields": [["name", "type"], …]`, with each name once.
pub fn read_fields(node: &Node<'_>, sink: &mut Sink) -> Option<Vec<EventField>> {
    let entries = node.array(sink)?;
    let fields: Vec<Option<EventField>> = entries.iter().map(|entry| read_field(entry, sink)).collect();
    let fields: Vec<EventField> = fields.into_iter().collect::<Option<_>>()?;

    let repeated = fields
        .iter()
        .enumerate()
        .find(|(position, field)| fields.iter().take(*position).any(|earlier| earlier.name == field.name));

    if let Some((position, field)) = repeated {
        sink.push(Diagnostic::new(
            Code::DuplicateName,
            &format!("{}/{position}", node.pointer),
            format!("another field is named `{}`", field.name),
        ));

        return None;
    }

    Some(fields)
}

fn read_field(node: &Node<'_>, sink: &mut Sink) -> Option<EventField> {
    let pair = node.array(sink)?;
    let [name, field_type] = pair.as_slice() else {
        sink.push(Diagnostic::new(Code::WrongType, &node.pointer, "a field is `[\"name\", <type>]`"));
        return None;
    };
    let name = name.str(sink)?;

    if !is_name(name) {
        sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, format!("`{name}` is not a field name")));
        return None;
    }

    Some(EventField { name: name.to_owned(), base: read_type(field_type, sink)? })
}

/// The value types that an event field can hold.
fn scalars() -> impl Iterator<Item = (&'static str, BaseType)> {
    BASE_TYPE_NAMES.into_iter().filter(|(_, base)| !matches!(base, BaseType::Mint | BaseType::Intent))
}

fn read_type(node: &Node<'_>, sink: &mut Sink) -> Option<BaseType> {
    let text = node.str(sink)?;
    let scalar = scalars().find(|(name, _)| *name == text).map(|(_, base)| base);

    if scalar.is_none() {
        let names: Vec<&str> = scalars().map(|(name, _)| name).collect();
        sink.push(
            Diagnostic::new(Code::InvalidValue, &node.pointer, format!("`{text}` is not an event field type"))
                .help(format!("the types are {}", list(&names))),
        );
    }

    scalar
}

impl EventTables {
    pub fn add(&mut self, event: &EventLayout, pool: &mut Pool) -> Option<()> {
        let fields = self.add_fields(&event.fields, pool)?;

        self.events.push(EventV1 {
            name: pool.add(event.name.as_bytes()),
            program: event.program.into(),
            discriminator: event.discriminator,
            fields,
        });

        Some(())
    }

    fn add_fields(&mut self, fields: &[EventField], pool: &mut Pool) -> Option<Range<EventFields>> {
        let types: Vec<intents_spec::Index<intents_spec::layout::EventTypes>> = fields
            .iter()
            .map(|field| self.add_type(field.base).map(intents_spec::Index::new))
            .collect::<Option<_>>()?;
        let first = u8::try_from(self.fields.len()).ok()?;

        self.fields.extend(
            fields
                .iter()
                .zip(types)
                .map(|(field, field_type)| EventFieldV1 { name: pool.add(field.name.as_bytes()), field_type }),
        );

        Some(Range::new(first, u8::try_from(fields.len()).ok()?))
    }

    /// The index of `base`, which an equal type already in the table shares.
    fn add_type(&mut self, base: BaseType) -> Option<u8> {
        let entry = EventTypeV1::new(base);

        let index = self.types.iter().position(|known| *known == entry).unwrap_or_else(|| {
            self.types.push(entry);
            self.types.len().saturating_sub(1)
        });

        u8::try_from(index).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn layout(fields: serde_json::Value) -> EventLayout {
        let mut sink = Sink::default();
        let fields = read_fields(&Node::root(&fields), &mut sink).unwrap();

        EventLayout {
            name: "Paid".to_owned(),
            program: ValueRef::default(),
            discriminator: discriminator("Paid"),
            fields,
        }
    }

    #[test]
    fn the_discriminator_is_anchors() {
        assert_eq!(discriminator("DepositResultEvent"), [0x7b, 0x40, 0xdc, 0x04, 0x58, 0x67, 0x7f, 0xcc]);
    }

    #[test]
    fn a_field_names_a_scalar() {
        let event = layout(json!([["user", "address"], ["amount", "u64"]]));

        assert_eq!(event.field_type("user"), Ok(BaseType::Address));
        assert_eq!(event.field_type("amount"), Ok(BaseType::U64));
        assert!(event.field_type("fee").is_err());
    }

    #[test]
    fn a_field_type_is_a_scalar() {
        let mut sink = Sink::default();
        let fields = json!([["legs", { "vec": "u64" }]]);

        assert_eq!(read_fields(&Node::root(&fields), &mut sink), None);
    }

    #[test]
    fn two_fields_of_one_type_share_it() {
        let event = layout(json!([["a", "u64"], ["b", "u64"], ["c", "address"]]));
        let mut tables = EventTables::default();
        tables.add(&event, &mut Pool::default()).unwrap();

        assert_eq!(tables.types.len(), 2);
        assert_eq!(tables.fields.len(), 3);
    }
}
