//! An interface's source JSON as the UX rules read it: its inputs, outputs and reads, and where the
//! wallet takes each input's value from, as `packages/intents-command/src/model/inputs.ts` decides.

use serde_json::Value;

/// The read that suggests each bound that the person states, as the wallet names it.
pub(super) const QUOTE_READ: &str = "quote";

/// The label kind of an input that a multisig's page fills from its scope.
pub(super) const SCOPE_LABEL_KIND: &str = "multisig";

/// The label kind of an input that the wallet fills with its own scope.
pub(super) const OWN_SCOPE_KIND: &str = "scope";

pub(super) struct Interface<'v> {
    pub id: &'v str,
    pub value: &'v Value,
    pub read: bool,
    pub inputs: Vec<Input<'v>>,
    pub outputs: Vec<Output<'v>>,
    pub reads: Vec<Read<'v>>,
    pub display: &'v str,
}

/// Where the wallet takes an input's value from. `Lookup` is a read's output that the person may
/// state instead, such as a withdrawal's asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role<'v> {
    Acting,
    NewKey,
    Read { read: &'v str, output: &'v str },
    Lookup { read: &'v str, output: &'v str },
    Option,
    Stated,
}

pub(super) struct Input<'v> {
    pub index: usize,
    pub name: &'v str,
    pub value: &'v Value,
}

pub(super) struct Output<'v> {
    pub index: usize,
    pub name: &'v str,
    pub value: &'v Value,
}

/// A read that the interface states: its name, its interface range, and the inputs that it binds.
pub(super) struct Read<'v> {
    pub name: &'v str,
    pub interface: &'v str,
    pub bound: Vec<&'v str>,
}

fn text<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key).and_then(Value::as_str)
}

/// `{reads.<read>.outputs.<output>}` as its read and output.
fn read_output(reference: &str) -> Option<(&str, &str)> {
    let inner = reference.strip_prefix("{reads.")?.strip_suffix('}')?;
    let (read, output) = inner.split_once(".outputs.")?;

    is_name(read).then_some(())?;
    is_name(output).then_some((read, output))
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The name that a reference such as `{outputs.shareMint}` names, after `{<kind>.`.
pub(super) fn referenced<'t>(reference: &'t str, kind: &str) -> Option<&'t str> {
    let inner = reference.strip_prefix('{')?.strip_suffix('}')?.strip_prefix(kind)?.strip_prefix('.')?;

    is_name(inner).then_some(inner)
}

impl<'v> Interface<'v> {
    /// The interface that `value` holds, or `None` for another kind of document.
    pub fn of(value: &'v Value) -> Option<Self> {
        (text(value, "kind")? == "interface").then_some(())?;

        let entries = |key: &str| value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let named = |entry: &'v Value| text(entry, "name");
        let inputs = entries("inputs")
            .iter()
            .enumerate()
            .filter_map(|(index, value)| Some(Input { index, name: named(value)?, value }))
            .collect();
        let outputs = entries("outputs")
            .iter()
            .enumerate()
            .filter_map(|(index, value)| Some(Output { index, name: named(value)?, value }))
            .collect();
        let reads = entries("reads")
            .iter()
            .filter_map(|read| {
                let bound = read.get("inputs").and_then(Value::as_object);

                Some(Read {
                    name: named(read)?,
                    interface: text(read, "interface")?,
                    bound: bound.into_iter().flatten().map(|(name, _)| name.as_str()).collect(),
                })
            })
            .collect();

        Some(Self {
            id: text(value, "id")?,
            value,
            read: value.get("read").and_then(Value::as_bool) == Some(true),
            inputs,
            outputs,
            reads,
            display: text(value, "display").unwrap_or_default(),
        })
    }

    /// Whether the registry offers the interface: its `index` approves an implementation.
    pub fn approved(&self) -> bool {
        self.value.pointer("/index/approvals").and_then(Value::as_object).is_some_and(|approvals| {
            approvals.values().any(|versions| versions.as_array().is_some_and(|versions| !versions.is_empty()))
        })
    }

    /// The ids of the implementations that the `index` approves.
    pub fn approvals(&self) -> Vec<&'v str> {
        let approvals = self.value.pointer("/index/approvals").and_then(Value::as_object);

        approvals.into_iter().flatten().map(|(id, _)| id.as_str()).collect()
    }

    /// An action that the person types: it writes, and the registry offers it.
    pub fn is_action(&self) -> bool {
        !self.read && self.approved()
    }

    pub fn input(&self, name: &str) -> Option<&Input<'v>> {
        self.inputs.iter().find(|input| input.name == name)
    }

    /// The inputs that the person states and a read suggests, such as a swap's minimum out. A read
    /// is economic when it is the quote, it fills an amount, or a postcondition names what it fills.
    pub fn bounds(&self) -> Vec<&Input<'v>> {
        let conditions = self.value.get("postConditions").map(Value::to_string).unwrap_or_default();
        let filled: Vec<(&Input<'v>, &str)> = self
            .inputs
            .iter()
            .filter_map(|input| match input.role() {
                Role::Read { read, .. } => Some((input, read)),
                Role::Acting | Role::NewKey | Role::Lookup { .. } | Role::Option | Role::Stated => None,
            })
            .collect();
        let named = |input: &Input<'_>| conditions.contains(&format!("\"{{inputs.{}}}\"", input.name));
        let economic = |read: &str| {
            read == QUOTE_READ
                || filled.iter().any(|(input, from)| {
                    *from == read && (input.amount_unit().is_some() || (input.base() != Some("intent") && named(input)))
                })
        };

        filled.iter().filter(|(_, read)| economic(read)).map(|(input, _)| *input).collect()
    }

    /// Whether a multisig's page offers the action: a stated input names a multisig.
    pub fn in_multisig_scope(&self) -> bool {
        self.inputs.iter().any(Input::scope_fills)
    }
}

impl<'v> Input<'v> {
    pub fn pointer(&self) -> String {
        format!("/inputs/{}", self.index)
    }

    fn flag(&self, key: &str) -> bool {
        self.value.get(key).and_then(Value::as_bool) == Some(true)
    }

    pub fn label_kind(&self) -> Option<&'v str> {
        text(self.value, "labelKind")
    }

    /// The base type, such as `u64`, of a single value or of a list's items.
    pub fn base(&self) -> Option<&'v str> {
        match self.value.get("type")? {
            Value::String(base) => Some(base),
            Value::Object(object) => object.get("array").and_then(Value::as_str),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => None,
        }
    }

    pub fn is_list(&self) -> bool {
        self.value.get("type").is_some_and(Value::is_object)
    }

    pub fn is_integer(&self) -> bool {
        self.base().is_some_and(|base| {
            matches!(base, "u8" | "u16" | "u32" | "u64" | "u128" | "i8" | "i16" | "i32" | "i64" | "i128")
        })
    }

    /// Whether a person can type the input's value. Bytes, for one, has no slot.
    pub fn is_typed(&self) -> bool {
        let single = matches!(self.base(), Some("mint" | "address" | "string" | "bool" | "intent"));

        (self.is_integer() || single) && !(self.is_list() && self.base() == Some("intent"))
    }

    /// The `display.amount` object: the mint or the decimals of the amount.
    pub fn amount_unit(&self) -> Option<&'v Value> {
        self.value.pointer("/display/amount")
    }

    pub fn rank(&self) -> Option<&'v str> {
        text(self.value, "rank")
    }

    pub fn role(&self) -> Role<'v> {
        if self.flag("signer") {
            return if self.flag("new") { Role::NewKey } else { Role::Acting };
        }

        if let Some((read, output)) = text(self.value, "from").and_then(read_output) {
            return match self.label_kind().is_none() || read == QUOTE_READ {
                true => Role::Read { read, output },
                false => Role::Lookup { read, output },
            };
        }

        match self.value.get("default").is_some() || self.flag("optional") {
            true => Role::Option,
            false => Role::Stated,
        }
    }

    /// Whether a multisig's page fills the input from its scope.
    pub fn scope_fills(&self) -> bool {
        self.label_kind() == Some(SCOPE_LABEL_KIND) && self.role() == Role::Stated
    }

    /// Whether the wallet fills the input with its own scope, as `ownScopeFills` decides. An address
    /// named `scope` without a label kind takes the kind `scope`.
    pub fn own_scope_fills(&self) -> bool {
        let kind = self.label_kind().or((self.name == OWN_SCOPE_KIND).then_some(OWN_SCOPE_KIND));

        kind == Some(OWN_SCOPE_KIND) && self.base() == Some("address") && self.role() == Role::Stated
    }
}

impl<'v> Output<'v> {
    pub fn pointer(&self) -> String {
        format!("/outputs/{}", self.index)
    }

    pub fn amount_unit(&self) -> Option<&'v Value> {
        self.value.pointer("/display/amount")
    }
}
