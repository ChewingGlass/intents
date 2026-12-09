//! `applies` hints: `{ "account", "owner", "discriminator" }`, `{ "value", "present" }`,
//! `{ "value", "equals" }`, and from spec 1.8 `{ "value", "notEquals" }`, `{ "value", "atLeast" }` and
//! `{ "value", "atMost" }`, whose bound is an integer in base units. From spec 1.12 an owner hint
//! takes `extension` or `withoutExtension` in place of `discriminator`: a Token-2022 extension that
//! the account holds or lacks, such as `transferFeeConfig`. From spec 1.14 it takes `offset` and
//! `optionEquals`: a set `COption` address at that offset equals an input. Each takes an optional `message`
//! that a client shows when the check fails. An owner hint names an input or an account of the
//! recipe, such as a PDA of the input.

use sdp_intents_spec::wire::{AppliesV1, PoolRefV1, ValueRefV1};
use sdp_intents_spec::{AppliesKind, OptionEquals, ValueRef, ValueSource, OPTION_EQUALS_BYTES};

use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::{literal_bytes, EncodingName};
use crate::envelope::reported;
use crate::reader::{Node, Object};
use crate::reference::{parse_value, Scope, ValueText};
use crate::scope::{Allowed, Names};

const DISCRIMINATOR_BYTES: usize = 8;

/// An owner hint at `index` of the `applies` table that names the account `reference`.
pub(super) struct AccountHint {
    index: usize,
    reference: String,
    pointer: String,
}

/// A check and its message, or the default for none.
struct Hint {
    applies: AppliesV1,
    message: PoolRefV1,
}

impl Build<'_, '_> {
    pub(super) fn read_applies(&mut self, node: &Node<'_>) {
        let Some(nodes) = node.array(self.sink) else {
            return;
        };

        for node in &nodes {
            if let Some(hint) = self.read_hint(node) {
                self.applies.push(hint.applies);
                self.applies_messages.push(hint.message);
            }
        }

        if self.applies_messages.iter().all(|message| *message == PoolRefV1::default()) {
            self.applies_messages.clear();
        }
    }

    /// Whether a check needs spec 1.8.
    pub(super) fn applies_later(&self) -> bool {
        let later = |applies: &AppliesV1| {
            AppliesKind::try_from(applies.kind).is_ok_and(|kind| kind == AppliesKind::InputNotEquals || kind.is_bound())
        };

        !self.applies_messages.is_empty() || self.applies.iter().any(later)
    }

    /// Whether a check needs spec 1.14.
    pub(super) fn checks_options(&self) -> bool {
        self.applies.iter().any(|applies| applies.kind == u8::from(AppliesKind::OptionEquals))
    }

    /// Whether a check needs spec 1.12.
    pub(super) fn checks_extensions(&self) -> bool {
        self.applies.iter().any(|applies| AppliesKind::try_from(applies.kind).is_ok_and(AppliesKind::is_extension))
    }

    pub(super) fn applies_messages(&self) -> &[PoolRefV1] {
        &self.applies_messages
    }

    fn read_hint(&mut self, node: &Node<'_>) -> Option<Hint> {
        let mut object = node.object(self.sink)?;
        let message = object.field("message").and_then(|message| self.read_message(&message));

        let applies = if object.field("account").is_some() {
            self.read_owner_hint(&mut object)
        } else if object.field("present").is_some() {
            self.read_present_hint(&mut object)
        } else if object.field("equals").is_some() {
            self.read_equals_hint(&mut object, "equals", AppliesKind::InputEquals)
        } else if object.field("notEquals").is_some() {
            self.read_equals_hint(&mut object, "notEquals", AppliesKind::InputNotEquals)
        } else if object.field("atLeast").is_some() {
            self.read_bound_hint(&mut object, "atLeast", AppliesKind::InputAtLeast)
        } else if object.field("atMost").is_some() {
            self.read_bound_hint(&mut object, "atMost", AppliesKind::InputAtMost)
        } else {
            self.sink.push(
                Diagnostic::new(
                    Code::InvalidValue,
                    &node.pointer,
                    "an `applies` hint checks an account owner or an input",
                )
                .help(
                    "write `{ \"account\", \"owner\" }`, or `{ \"value\" }` with `present`, `equals`, `notEquals`, `atLeast` or `atMost`",
                ),
            );
            None
        };
        object.finish(self.sink);

        Some(Hint { applies: applies?, message: message.unwrap_or_default() })
    }

    /// A message is plain text that a person reads, with no placeholder.
    fn read_message(&mut self, node: &Node<'_>) -> Option<PoolRefV1> {
        let text = node.str(self.sink)?;

        if text.is_empty() || !sdp_intents_spec::text::signable_literal(text.as_bytes()) {
            self.sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, "an `applies` message is printable text")
                    .help("write printable ASCII with no `{`, `}` or `|`"),
            );

            return None;
        }

        Some(self.pool.add(text.as_bytes()))
    }

    /// Resolves the owner hints that name an account, after the recipe declares its accounts.
    pub(super) fn resolve_account_hints(&mut self) {
        let hints = core::mem::take(&mut self.account_hints);

        for hint in hints {
            let Ok(ValueText::Reference(reference)) = parse_value(&hint.reference) else { continue };
            let names =
                Names::new(self.schema, &self.account_names, Allowed { payers: false, accounts: true, builder: false });
            let value = names.resolve(reference, &hint.pointer, self.sink).map(|resolved| resolved.value);

            if let (Some(value), Some(applies)) = (value, self.applies.get_mut(hint.index)) {
                applies.value = value;
            }
        }
    }

    /// An input, or an account that [`Self::resolve_account_hints`] resolves later.
    fn read_owner_subject(&mut self, node: &Node<'_>) -> Option<ValueRefV1> {
        let text = node.str(self.sink)?;

        match reported(parse_value(text), node, self.sink)? {
            ValueText::Reference(reference) if reference.scope == Scope::Accounts => {
                let reference = text.to_owned();
                self.account_hints.push(AccountHint {
                    index: self.applies.len(),
                    reference,
                    pointer: node.pointer.clone(),
                });

                Some(ValueRefV1::from(ValueRef { source: ValueSource::Account, index: 0 }))
            }
            ValueText::Reference(_) | ValueText::Literal(_) => self.read_input(node),
        }
    }

    fn read_owner_hint(&mut self, object: &mut Object<'_>) -> Option<AppliesV1> {
        let value = object.required("account", self.sink).and_then(|account| self.read_owner_subject(&account));
        let owner = object.required("owner", self.sink).and_then(|owner| self.read_literal_address(&owner));
        if let Some(equals) = object.field("optionEquals") {
            return self.read_option_hint(object, value?, owner?, &equals);
        }

        let has = object.field("extension");
        let lacks = object.field("withoutExtension");

        let (kind, extension) = match (has, lacks) {
            (None, None) => return self.read_discriminator_hint(object, value?, owner?),
            (Some(node), None) => (AppliesKind::HasExtension, node),
            (None, Some(node)) => (AppliesKind::LacksExtension, node),
            (Some(_), Some(node)) => {
                self.sink.push(Diagnostic::new(
                    Code::InvalidValue,
                    &node.pointer,
                    "a hint takes `extension` or `withoutExtension`, not both",
                ));
                return None;
            }
        };

        if let Some(node) = object.field("discriminator") {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                "an extension hint checks no discriminator",
            ));
            return None;
        }

        let extension = self.read_extension(&extension)?;
        let mut bytes = [0; DISCRIMINATOR_BYTES];
        bytes.iter_mut().zip(extension.to_le_bytes()).for_each(|(slot, byte)| *slot = byte);

        Some(AppliesV1 {
            kind: kind.into(),
            value: value?,
            owner: owner?,
            discriminator_len: sdp_intents_spec::EXTENSION_BYTES,
            discriminator: bytes,
        })
    }

    /// A Token-2022 extension by its camelCase name, such as `transferFeeConfig`.
    fn read_extension(&mut self, node: &Node<'_>) -> Option<u16> {
        let name = node.str(self.sink)?;
        let found = sdp_intents_spec::token::EXTENSION_TYPES.iter().find(|(known, _)| *known == name);

        if found.is_none() {
            self.sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, format!("`{name}` is not a Token-2022 extension"))
                    .help("write the extension's camelCase name, such as `transferFeeConfig`"),
            );
        }

        found.map(|(_, extension)| *extension)
    }

    fn read_discriminator_hint(&mut self, object: &mut Object<'_>, value: ValueRefV1, owner: u8) -> Option<AppliesV1> {
        let discriminator = match object.field("discriminator") {
            Some(node) => Some(self.read_discriminator(&node)?),
            None => Some(Vec::new()),
        };

        let discriminator = discriminator?;
        let mut bytes = [0; DISCRIMINATOR_BYTES];
        bytes.iter_mut().zip(&discriminator).for_each(|(slot, byte)| *slot = *byte);

        Some(AppliesV1 {
            kind: AppliesKind::Owner.into(),
            value,
            owner,
            discriminator_len: self.fit(discriminator.len(), "bytes of a discriminator")?,
            discriminator: bytes,
        })
    }

    /// `{ "account", "owner", "offset", "optionEquals": "{inputs.authority}" }`: at `offset` the
    /// account holds a set `COption` whose address is the input's (spec 1.14).
    fn read_option_hint(
        &mut self,
        object: &mut Object<'_>,
        value: ValueRefV1,
        owner: u8,
        equals: &Node<'_>,
    ) -> Option<AppliesV1> {
        let offset = object.required("offset", self.sink).and_then(|offset| {
            let parsed = offset.str(self.sink)?.parse::<u32>();

            parsed
                .map_err(|_| {
                    let finding = "an offset is a `u32` count of bytes, as a string such as `\"4\"`";
                    self.sink.push(Diagnostic::new(Code::InvalidValue, &offset.pointer, finding));
                })
                .ok()
        });
        let input = self.read_key_input(equals);
        let check = OptionEquals { offset: offset?, input: ValueRef::try_from(input?).ok()? };

        Some(AppliesV1 {
            kind: AppliesKind::OptionEquals.into(),
            value,
            owner,
            discriminator_len: OPTION_EQUALS_BYTES,
            discriminator: check.to_discriminator(),
        })
    }

    /// An input that holds one address or mint.
    fn read_key_input(&mut self, node: &Node<'_>) -> Option<ValueRefV1> {
        let value = self.read_input(node)?;
        let shape = ValueRef::try_from(value).ok().and_then(|value| {
            let fields = match value.source == ValueSource::Input {
                true => &self.schema.inputs,
                false => &self.schema.own_inputs,
            };

            fields.get(usize::from(value.index)).map(|field| field.shape.value_type)
        });
        let key = shape.is_some_and(|value_type| {
            !value_type.array
                && matches!(value_type.base, sdp_intents_spec::BaseType::Address | sdp_intents_spec::BaseType::Mint)
        });

        if !key {
            self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, "`optionEquals` names an address input"));
            return None;
        }

        Some(value)
    }

    fn read_present_hint(&mut self, object: &mut Object<'_>) -> Option<AppliesV1> {
        let value = object.required("value", self.sink).and_then(|value| self.read_input(&value));
        let present = object.required("present", self.sink).and_then(|present| present.bool(self.sink));
        let kind = if present? { AppliesKind::InputPresent } else { AppliesKind::InputAbsent };

        Some(AppliesV1 { kind: kind.into(), value: value?, ..AppliesV1::default() })
    }

    fn read_equals_hint(&mut self, object: &mut Object<'_>, key: &str, kind: AppliesKind) -> Option<AppliesV1> {
        let value = object.required("value", self.sink).and_then(|value| self.read_input(&value));
        let equals = object.required(key, self.sink).and_then(|equals| self.read_literal_address(&equals));

        Some(AppliesV1 { kind: kind.into(), value: value?, owner: equals?, ..AppliesV1::default() })
    }

    /// The bound is a decimal `u64` in base units, as a string, and the input an unsigned integer.
    fn read_bound_hint(&mut self, object: &mut Object<'_>, key: &str, kind: AppliesKind) -> Option<AppliesV1> {
        let value = object.required("value", self.sink).and_then(|value| self.read_input(&value));
        let bound = object.required(key, self.sink).and_then(|bound| {
            let parsed = bound.str(self.sink)?.parse::<u64>();

            parsed
                .map_err(|_| {
                    self.sink.push(
                        Diagnostic::new(Code::InvalidValue, &bound.pointer, "a bound is a `u64` in base units")
                            .help("write a decimal integer as a string, such as `\"1000000000\"`"),
                    );
                })
                .ok()
        });

        Some(AppliesV1 {
            kind: kind.into(),
            value: value?,
            discriminator_len: u8::try_from(DISCRIMINATOR_BYTES).ok()?,
            discriminator: bound?.to_le_bytes(),
            ..AppliesV1::default()
        })
    }

    /// A hint runs before the recipe, so it can name only inputs.
    fn read_input(&mut self, node: &Node<'_>) -> Option<ValueRefV1> {
        let text = node.str(self.sink)?;

        let reference = match reported(parse_value(text), node, self.sink)? {
            ValueText::Reference(reference) if reference.scope == Scope::Inputs => reference,
            ValueText::Reference(_) | ValueText::Literal(_) => {
                self.sink.push(
                    Diagnostic::new(Code::InvalidValue, &node.pointer, "an `applies` hint can name only an input")
                        .help("name an input, such as `{inputs.mint}`"),
                );
                return None;
            }
        };

        let names = Names::new(self.schema, &[], Allowed { payers: false, accounts: false, builder: false });

        names.resolve(reference, &node.pointer, self.sink).map(|resolved| resolved.value)
    }

    fn read_discriminator(&mut self, node: &Node<'_>) -> Option<Vec<u8>> {
        let text = node.str(self.sink)?;
        let bytes = reported(literal_bytes(EncodingName::Hex, text), node, self.sink)?;

        if bytes.len() > DISCRIMINATOR_BYTES {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                format!("{} bytes, and a discriminator is at most 8", bytes.len()),
            ));
            return None;
        }

        Some(bytes)
    }
}
