//! The byte layout of each IDL account, so that a read can name an account field by its IDL path
//! instead of its offset: `{"account": "{accounts.state}", "field": "marinade.State.msol_price"}`
//! becomes the `owner` and the `offset` of that field, and its `length` inside a `read` segment.
//!
//! A layout holds the fields up to the first field whose size varies, such as a vector or an option.
//! It reads the IDL JSON directly: an Anchor IDL's `accounts` and `types`, or a Codama tree's
//! `accountNode` data with its `definedTypeLinkNode` links.

use serde_json::{Map, Value};

use super::idls::not_found;
use crate::suggest::closest;

/// One account of the IDL, by its IDL name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AccountLayout {
    pub name: String,
    pub fields: Vec<FieldAt>,
    /// The bytes that start every account of this type, when the IDL states them.
    pub discriminator: Option<Vec<u8>>,
}

/// A field of an account, with the path below the account joined by `.`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldAt {
    pub path: String,
    pub offset: usize,
    pub size: usize,
    /// The size of one element when the field is a fixed array. A path names an element by its index.
    pub element_size: Option<usize>,
}

pub(crate) fn accounts(idl: &Value) -> Vec<AccountLayout> {
    match idl.get("kind").and_then(Value::as_str) {
        Some("rootNode") => codama_accounts(idl.get("program").unwrap_or(&Value::Null)),
        _ => anchor_accounts(idl),
    }
}

/// The fields of a struct in order, each at its offset, and the struct's size when it is fixed.
#[derive(Default)]
struct Walk {
    fields: Vec<FieldAt>,
    offset: usize,
    complete: bool,
}

impl Walk {
    /// Adds a field and its inner fields. A field whose size varies ends the walk.
    fn field(&mut self, path: String, sized: Option<Sized>) {
        let Some(sized) = sized.filter(|_| self.complete) else {
            self.complete = false;
            return;
        };

        let element_size = sized.element_size;
        self.fields.push(FieldAt { path: path.clone(), offset: self.offset, size: sized.size, element_size });
        let inner = sized.inner.into_iter().map(|field| FieldAt {
            path: format!("{path}.{}", field.path),
            offset: self.offset.saturating_add(field.offset),
            ..field
        });
        self.fields.extend(inner);
        self.offset = self.offset.saturating_add(sized.size);
    }

    fn sized(self) -> Option<Sized> {
        self.complete.then_some(Sized { size: self.offset, inner: self.fields, element_size: None })
    }
}

/// A type of fixed size, with the fields inside it when it is a struct, and the size of one element
/// when it is an array.
struct Sized {
    size: usize,
    inner: Vec<FieldAt>,
    element_size: Option<usize>,
}

fn scalar(size: usize) -> Option<Sized> {
    Some(Sized { size, inner: Vec::new(), element_size: None })
}

fn repeated(item: Option<Sized>, count: Option<u64>) -> Option<Sized> {
    let element_size = item?.size;
    let size = element_size.checked_mul(usize::try_from(count?).ok()?)?;

    Some(Sized { size, inner: Vec::new(), element_size: Some(element_size) })
}

fn anchor_accounts(idl: &Value) -> Vec<AccountLayout> {
    let types = idl.get("types").and_then(Value::as_array).cloned().unwrap_or_default();
    let list = idl.get("accounts").and_then(Value::as_array).cloned().unwrap_or_default();

    list.iter()
        .filter_map(|account| {
            let name = account.get("name")?.as_str()?;
            let discriminator = account
                .get("discriminator")
                .and_then(Value::as_array)
                .map(|bytes| bytes.iter().filter_map(|byte| u8::try_from(byte.as_u64()?).ok()).collect::<Vec<u8>>());
            let start = discriminator.as_ref().map_or(8, Vec::len);
            let mut walk = Walk { offset: start, complete: true, ..Walk::default() };
            let fields = anchor_type_def(&types, name)?.pointer("/type/fields")?.as_array()?.clone();
            fields.iter().for_each(|field| {
                walk.field(text(field, "name"), field.get("type").and_then(|ty| anchor_size(&types, ty)))
            });

            Some(AccountLayout { name: name.to_owned(), fields: walk.fields, discriminator })
        })
        .collect()
}

fn anchor_type_def<'t>(types: &'t [Value], name: &str) -> Option<&'t Value> {
    types.iter().find(|definition| definition.get("name").and_then(Value::as_str) == Some(name))
}

fn anchor_size(types: &[Value], type_value: &Value) -> Option<Sized> {
    if let Some(name) = type_value.as_str() {
        return scalar(primitive_size(name)?);
    }

    if let Some([item, Value::Number(count)]) = type_value.get("array").and_then(Value::as_array).map(Vec::as_slice) {
        return repeated(anchor_size(types, item), count.as_u64());
    }

    let defined = type_value.get("defined")?;
    let name = defined.get("name").or(Some(defined)).and_then(Value::as_str)?;
    let definition = anchor_type_def(types, name)?.get("type")?;

    match definition.get("kind").and_then(Value::as_str)? {
        "struct" => {
            let mut walk = Walk { complete: true, ..Walk::default() };
            let fields = definition.get("fields")?.as_array()?;
            fields.iter().for_each(|field| {
                walk.field(text(field, "name"), field.get("type").and_then(|ty| anchor_size(types, ty)))
            });
            walk.sized()
        }
        "enum" => {
            let variants = definition.get("variants")?.as_array()?;
            variants.iter().all(|variant| variant.get("fields").is_none()).then(|| scalar(1))?
        }
        "type" => anchor_size(types, definition.get("alias")?),
        _ => None,
    }
}

fn primitive_size(name: &str) -> Option<usize> {
    match name {
        "bool" | "u8" | "i8" => Some(1),
        "u16" | "i16" => Some(2),
        "u32" | "i32" | "f32" => Some(4),
        "u64" | "i64" | "f64" => Some(8),
        "u128" | "i128" => Some(16),
        "u256" | "i256" | "pubkey" | "publicKey" => Some(32),
        _ => None,
    }
}

fn codama_accounts(program: &Value) -> Vec<AccountLayout> {
    let list = program.get("accounts").and_then(Value::as_array).cloned().unwrap_or_default();

    list.iter()
        .filter_map(|account| {
            let fields = account.pointer("/data/fields")?.as_array()?;
            let mut walk = Walk { complete: true, ..Walk::default() };
            fields.iter().for_each(|field| {
                walk.field(text(field, "identifier"), field.get("type").and_then(|ty| codama_size(program, ty)))
            });

            let discriminator = codama_discriminator(account, fields);

            Some(AccountLayout { name: text(account, "identifier"), fields: walk.fields, discriminator })
        })
        .collect()
}

/// The bytes of a constant discriminator at offset 0, or of the default value of the field that a
/// field discriminator at offset 0 names.
fn codama_discriminator(account: &Value, fields: &[Value]) -> Option<Vec<u8>> {
    let first = account.get("discriminators")?.as_array()?.first()?;
    if first.get("offset").and_then(Value::as_u64).unwrap_or(0) != 0 {
        return None;
    }

    let value = match first.get("kind")?.as_str()? {
        "constantDiscriminatorNode" => first.pointer("/constant/value")?,
        "fieldDiscriminatorNode" => {
            let name = first.get("name")?.as_str()?;
            fields
                .iter()
                .find(|field| field.get("identifier").and_then(Value::as_str) == Some(name))?
                .get("defaultValue")?
        }
        _ => return None,
    };

    match (value.get("kind")?.as_str()?, value.get("encoding").and_then(Value::as_str)) {
        ("bytesValueNode", Some("base16")) => {
            crate::encoding::literal_bytes(crate::encoding::parse("hex")?, value.get("data")?.as_str()?).ok()
        }
        _ => None,
    }
}

fn codama_size(program: &Value, node: &Value) -> Option<Sized> {
    let fixed = node.get("transforms").and_then(Value::as_array).into_iter().flatten().find_map(|transform| {
        (transform.get("kind")?.as_str()? == "fixedSizeTransformNode").then(|| transform.get("size")?.as_u64())?
    });
    if let Some(size) = fixed {
        return scalar(usize::try_from(size).ok()?);
    }

    match node.get("kind")?.as_str()? {
        "integerTypeNode" => scalar(integer_size(node.get("format")?.as_str()?)?),
        "booleanTypeNode" => codama_size(program, node.get("size")?),
        "publicKeyTypeNode" => scalar(32),
        "fixedSizeTypeNode" => scalar(usize::try_from(node.get("size")?.as_u64()?).ok()?),
        // A fixed option keeps the bytes of its item when it is empty, as an SPL Token `COption`.
        "optionTypeNode" if node.get("fixed") == Some(&Value::Bool(true)) => {
            let prefix = codama_size(program, node.get("prefix")?)?.size;
            scalar(prefix.checked_add(codama_size(program, node.get("item")?)?.size)?)
        }
        "arrayTypeNode" => {
            let count = node.get("count")?;
            let fixed_count = (count.get("kind")?.as_str()? == "fixedCountNode").then(|| count.get("value")?.as_u64());
            repeated(codama_size(program, node.get("item")?), fixed_count?)
        }
        "definedTypeLinkNode" => {
            let name = node.get("identifier")?.as_str()?;
            let types = program.get("definedTypes")?.as_array()?;
            let definition =
                types.iter().find(|definition| definition.get("identifier").and_then(Value::as_str) == Some(name))?;
            codama_size(program, definition.get("type")?)
        }
        "structTypeNode" => {
            let mut walk = Walk { complete: true, ..Walk::default() };
            let fields = node.get("fields")?.as_array()?;
            fields.iter().for_each(|field| {
                walk.field(text(field, "identifier"), field.get("type").and_then(|ty| codama_size(program, ty)))
            });
            walk.sized()
        }
        "enumTypeNode" => {
            let variants = node.get("variants")?.as_array()?;
            let unit =
                variants.iter().all(|variant| variant.get("kind") == Some(&Value::from("enumEmptyVariantTypeNode")));
            unit.then(|| codama_size(program, node.get("size")?))?
        }
        _ => None,
    }
}

fn integer_size(format: &str) -> Option<usize> {
    primitive_size(format).filter(|_| format != "bool")
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// The account layouts of one IDL of a program file, by its name in `idls`, under the program that
/// owns those accounts.
#[derive(Clone, Copy)]
pub(crate) struct ProgramLayouts<'i> {
    pub name: &'i str,
    pub program: &'i str,
    pub accounts: &'i [AccountLayout],
}

/// `value` with each name of an IDL account written as the bytes that a hand-written document
/// holds:
/// - A read that names a `field` gets the field's `owner`, `offset` and, inside a `read` segment,
///   its `length`. An account's `"address": { "read": … }` is always 32 bytes, so it takes no
///   `length`.
/// - An `accountType` becomes the account type's `owner` and `discriminator`.
/// - An authority of an account kind that names a `field` gets its `offset`.
///
/// Each name is `<idl>.<Account>`, or `<idl>.<Account>.<field>`. A stated `owner` must be the
/// program of that IDL. An unknown name is an error that names it.
pub(crate) fn resolve_fields(value: &Value, idls: &[ProgramLayouts<'_>]) -> Result<Value, String> {
    resolve_at(value, Place::default(), idls)
}

/// The key of a value, and the key of the object that holds it.
#[derive(Clone, Copy, Default)]
struct Place<'k> {
    key: Option<&'k str>,
    parent: Option<&'k str>,
}

fn resolve_at(value: &Value, place: Place<'_>, idls: &[ProgramLayouts<'_>]) -> Result<Value, String> {
    match value {
        Value::Object(object) if object.contains_key("account") && object.contains_key("field") => {
            let segment = place.key == Some("read") && place.parent != Some("address");
            field_read(object, segment, idls)
        }
        Value::Object(object) => {
            let typed = account_type(object, idls)?;
            let typed = authorities(&typed, idls)?;

            typed
                .iter()
                .map(|(inner_key, inner)| {
                    let inner_place = Place { key: Some(inner_key), parent: place.key };
                    Ok((inner_key.clone(), resolve_at(inner, inner_place, idls)?))
                })
                .collect::<Result<Map<String, Value>, String>>()
                .map(Value::Object)
        }
        Value::Array(list) => list.iter().map(|inner| resolve_at(inner, Place::default(), idls)).collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Ok(value.clone()),
    }
}

/// The account that `<idl>.<Account>` names: its IDL, its layout, and the field path after it.
struct NamedAccount<'i, 'r> {
    idl: ProgramLayouts<'i>,
    layout: &'i AccountLayout,
    field: Option<&'r str>,
}

/// The account that `reference` names. A stated `owner` must be the program of the IDL.
fn named_account<'i, 'r>(
    reference: &'r str,
    owner: Option<&Value>,
    idls: &[ProgramLayouts<'i>],
) -> Result<NamedAccount<'i, 'r>, String> {
    let (name, rest) = reference
        .split_once('.')
        .ok_or_else(|| format!("`{reference}` names no IDL; write it as `<idl>.{reference}`"))?;
    let idl = idls.iter().find(|idl| idl.name == name).copied().ok_or_else(|| {
        let holder = idls.iter().find(|idl| idl.accounts.iter().any(|layout| layout.name == name));
        let known: Vec<&str> = idls.iter().map(|idl| idl.name).collect();
        let near = closest(name, known.iter().copied()).map(|near| format!("; did you mean `{near}`?"));

        match holder {
            Some(holder) => format!("`{reference}` names no IDL; write it as `{}.{reference}`", holder.name),
            None => format!("the program file has no IDL `{name}` in `{reference}`{}", near.unwrap_or_default()),
        }
    })?;
    let (account, field) = match rest.split_once('.') {
        Some((account, field)) => (account, Some(field)),
        None => (rest, None),
    };
    let layout = idl.accounts.iter().find(|layout| layout.name == account).ok_or_else(|| {
        let near = closest(account, idl.accounts.iter().map(|layout| layout.name.as_str()));
        not_found(&format!("{name}.{account}"), "account", near)
    })?;

    match owner.and_then(Value::as_str) {
        Some(owner) if owner != idl.program => {
            Err(format!("the owner {owner} is not the program of the IDL `{name}`, {}", idl.program))
        }
        Some(_) | None => Ok(NamedAccount { idl, layout, field }),
    }
}

/// The object with `accountType` in place of the `owner`, when the object states none, and the
/// `discriminator` of that account type.
fn account_type(object: &Map<String, Value>, idls: &[ProgramLayouts<'_>]) -> Result<Map<String, Value>, String> {
    let Some(name) = object.get("accountType") else { return Ok(object.clone()) };
    let name = name.as_str().ok_or("`accountType` names an IDL account as `<idl>.<Account>`")?;
    let NamedAccount { idl, layout, .. } = named_account(name, object.get("owner"), idls)?;
    let discriminator =
        layout.discriminator.as_deref().ok_or_else(|| format!("the IDL states no discriminator of `{name}`"))?;
    let owner = (!object.contains_key("owner")).then(|| ("owner".to_owned(), Value::from(idl.program)));
    let discriminator = ("discriminator".to_owned(), Value::from(crate::encoding::to_hex(discriminator)));

    Ok(object
        .iter()
        .flat_map(|(key, value)| match key.as_str() {
            "accountType" => owner.clone().into_iter().chain([discriminator.clone()]).collect::<Vec<_>>(),
            _ => vec![(key.clone(), value.clone())],
        })
        .collect())
}

/// The object with each authority that names a `field` given the field's `offset`.
fn authorities(object: &Map<String, Value>, idls: &[ProgramLayouts<'_>]) -> Result<Map<String, Value>, String> {
    let Some(Value::Array(list)) = object.get("authorities") else { return Ok(object.clone()) };
    if !list.iter().any(|authority| authority.get("field").is_some()) {
        return Ok(object.clone());
    }

    let resolved = list
        .iter()
        .map(|authority| match authority.get("field").and_then(Value::as_str) {
            Some(path) => {
                let found = field_at(path, object.get("owner"), idls)?.field;
                let kept = authority.as_object().into_iter().flatten().filter(|(key, _)| key.as_str() != "field");
                let offset = ("offset".to_owned(), Value::from(found.offset.to_string()));

                Ok(Value::Object(kept.map(|(key, value)| (key.clone(), value.clone())).chain([offset]).collect()))
            }
            None => Ok(authority.clone()),
        })
        .collect::<Result<Vec<Value>, String>>()?;
    let mut object = object.clone();
    object.insert("authorities".to_owned(), Value::Array(resolved));

    Ok(object)
}

/// A field that `<idl>.<Account>.<path>` names, and its IDL.
struct NamedField<'i> {
    idl: ProgramLayouts<'i>,
    field: FieldAt,
}

fn field_at<'i>(reference: &str, owner: Option<&Value>, idls: &[ProgramLayouts<'i>]) -> Result<NamedField<'i>, String> {
    let NamedAccount { idl, layout, field } = named_account(reference, owner, idls)?;
    let field = field.ok_or_else(|| format!("`{reference}` is not <idl>.<account>.<field>"))?;
    let fields: Vec<&FieldAt> = layout.fields.iter().collect();
    let found = fields
        .iter()
        .find(|candidate| candidate.path == field)
        .map(|candidate| (*candidate).clone())
        .or_else(|| array_element(&fields, field))
        .ok_or_else(|| format!("the IDL has no fixed-offset account field `{reference}`"))?;

    Ok(NamedField { idl, field: found })
}

fn field_read(object: &Map<String, Value>, with_length: bool, idls: &[ProgramLayouts<'_>]) -> Result<Value, String> {
    let path = object.get("field").and_then(Value::as_str).unwrap_or_default();
    let NamedField { idl, field: found } = field_at(path, object.get("owner"), idls)?;

    let length = with_length.then(|| ("length".to_owned(), Value::from(found.size.to_string())));
    let placed =
        [("owner".to_owned(), Value::from(idl.program)), ("offset".to_owned(), Value::from(found.offset.to_string()))];
    let kept = object.iter().filter(|(key, _)| !["field", "owner"].contains(&key.as_str()));

    Ok(Value::Object(kept.map(|(key, value)| (key.clone(), value.clone())).chain(placed).chain(length).collect()))
}

/// The element at `<array>.<index>` of a fixed array field.
fn array_element(fields: &[&FieldAt], path: &str) -> Option<FieldAt> {
    let (array, index) = path.rsplit_once('.')?;
    let index: usize = index.parse().ok()?;
    let field = fields.iter().find(|candidate| candidate.path == array)?;
    let element_size = field.element_size?;
    let start = index.checked_mul(element_size).filter(|start| *start < field.size)?;

    Some(FieldAt {
        path: path.to_owned(),
        offset: field.offset.checked_add(start)?,
        size: element_size,
        element_size: None,
    })
}
