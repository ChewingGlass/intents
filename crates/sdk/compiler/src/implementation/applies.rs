//! `applies` hints: `{ "account", "owner", "discriminator" }`, `{ "value", "present" }`,
//! `{ "value", "equals" }`, `{ "value", "notEquals" }` and `{ "value", "atLeast" }`, whose bound
//! is an integer in base units. An owner hint takes `extension` or `withoutExtension` in place of
//! `discriminator`: a Token-2022 extension that the account holds or lacks, such as
//! `transferFeeConfig`. Each takes an optional `message` that a client shows when the check fails.
//! An owner hint names an input or an account of the recipe, such as a PDA of the input.

use intents_spec::wire::ImplementationAddresses;
use intents_spec::wire::Text;
use intents_spec::{Applies, Index, InputRef, ValueRef, MAX_DISCRIMINATOR_BYTES};
use intents_spec::{AppliesV1, Discriminator};

use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::{literal_bytes, EncodingName};
use crate::envelope::reported;
use crate::reader::{Node, Object};
use crate::reference::{parse_value, Scope, ValueText};
use crate::scope::{Allowed, Names};

/// An owner hint at `index` of the `applies` table that names the account `reference`.
pub(super) struct AccountHint {
    index: usize,
    reference: String,
    pointer: String,
}

/// A check and its message, or the default for none.
struct Hint {
    applies: AppliesV1,
    message: Text,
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

        if self.applies_messages.iter().all(|message| *message == Text::default()) {
            self.applies_messages.clear();
        }
    }

    pub(super) fn applies_messages(&self) -> &[Text] {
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
            self.read_equals_hint(&mut object, "equals", Applies::input_equals)
        } else if object.field("notEquals").is_some() {
            self.read_equals_hint(&mut object, "notEquals", Applies::input_not_equals)
        } else if object.field("atLeast").is_some() {
            self.read_bound_hint(&mut object, "atLeast")
        } else {
            self.sink.push(
                Diagnostic::new(
                    Code::InvalidValue,
                    &node.pointer,
                    "an `applies` hint checks an account owner or an input",
                )
                .help(
                    "write `{ \"account\", \"owner\" }`, or `{ \"value\" }` with `present`, `equals`, `notEquals` or `atLeast`",
                ),
            );
            None
        };
        object.finish(self.sink);

        Some(Hint { applies: AppliesV1::new(applies?), message: message.unwrap_or_default() })
    }

    /// A message is plain text that a person reads, with no placeholder.
    fn read_message(&mut self, node: &Node<'_>) -> Option<Text> {
        let text = node.str(self.sink)?;

        if text.is_empty() || !intents_spec::template::text::signable_literal(text.as_bytes()) {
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

            let stored = self.applies.get_mut(hint.index);

            if let (Some(value), Some(stored)) = (value, stored) {
                if let Ok(check) = stored.applies() {
                    *stored = AppliesV1::new(with_account(check, value));
                }
            }
        }
    }

    /// An input, or an account that [`Self::resolve_account_hints`] resolves later.
    fn read_owner_subject(&mut self, node: &Node<'_>) -> Option<ValueRef> {
        let text = node.str(self.sink)?;

        match reported(parse_value(text), node, self.sink)? {
            ValueText::Reference(reference) if reference.scope == Scope::Accounts => {
                let reference = text.to_owned();
                self.account_hints.push(AccountHint {
                    index: self.applies.len(),
                    reference,
                    pointer: node.pointer.clone(),
                });

                Some(ValueRef::Account(Index::new(0)))
            }
            ValueText::Reference(_) | ValueText::Literal(_) => self.read_input(node).map(ValueRef::from),
        }
    }

    fn read_owner_hint(&mut self, object: &mut Object<'_>) -> Option<Applies> {
        let value = object.required("account", self.sink).and_then(|account| self.read_owner_subject(&account));
        let owner = object.required("owner", self.sink).and_then(|owner| self.read_literal_address(&owner));

        let has = object.field("extension");
        let lacks = object.field("withoutExtension");

        let (kind, extension): (ExtensionCheck, _) = match (has, lacks) {
            (None, None) => return self.read_discriminator_hint(object, value?, owner?),
            (Some(node), None) => (Applies::has_extension, node),
            (None, Some(node)) => (Applies::lacks_extension, node),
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

        Some(kind(value?, owner?, extension))
    }

    /// A Token-2022 extension by its camelCase name, such as `transferFeeConfig`.
    fn read_extension(&mut self, node: &Node<'_>) -> Option<u16> {
        let name = node.str(self.sink)?;
        let found = intents_spec::chain::token::EXTENSION_TYPES.iter().find(|(known, _)| *known == name);

        if found.is_none() {
            self.sink.push(
                Diagnostic::new(Code::InvalidValue, &node.pointer, format!("`{name}` is not a Token-2022 extension"))
                    .help("write the extension's camelCase name, such as `transferFeeConfig`"),
            );
        }

        found.map(|(_, extension)| *extension)
    }

    fn read_discriminator_hint(
        &mut self,
        object: &mut Object<'_>,
        value: ValueRef,
        owner: Index<ImplementationAddresses>,
    ) -> Option<Applies> {
        let discriminator = match object.field("discriminator") {
            Some(node) => self.read_discriminator(&node)?,
            None => Discriminator::default(),
        };

        Some(Applies::Owner { value, owner, discriminator })
    }

    fn read_present_hint(&mut self, object: &mut Object<'_>) -> Option<Applies> {
        let input = object.required("value", self.sink).and_then(|value| self.read_input(&value));
        let present = object.required("present", self.sink).and_then(|present| present.bool(self.sink));

        match present? {
            true => Some(Applies::input_present(input?)),
            false => Some(Applies::input_absent(input?)),
        }
    }

    fn read_equals_hint(&mut self, object: &mut Object<'_>, key: &str, kind: EqualsCheck) -> Option<Applies> {
        let input = object.required("value", self.sink).and_then(|value| self.read_input(&value));
        let equals = object.required(key, self.sink).and_then(|equals| self.read_literal_address(&equals));

        Some(kind(input?, equals?))
    }

    /// The bound is a decimal `u64` in base units, as a string, and the input an unsigned integer.
    fn read_bound_hint(&mut self, object: &mut Object<'_>, key: &str) -> Option<Applies> {
        let input = object.required("value", self.sink).and_then(|value| self.read_input(&value));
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

        Some(Applies::input_at_least(input?, bound?))
    }

    /// A hint runs before the recipe, so it can name only inputs.
    fn read_input(&mut self, node: &Node<'_>) -> Option<InputRef> {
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

        names.resolve(reference, &node.pointer, self.sink).and_then(|resolved| resolved.value.input_ref())
    }

    fn read_discriminator(&mut self, node: &Node<'_>) -> Option<Discriminator> {
        let text = node.str(self.sink)?;
        let bytes = reported(literal_bytes(EncodingName::Hex, text), node, self.sink)?;

        let discriminator = Discriminator::new(&bytes);

        if discriminator.is_none() {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                format!("{} bytes, and a discriminator is at most {MAX_DISCRIMINATOR_BYTES}", bytes.len()),
            ));
        }

        discriminator
    }
}

type EqualsCheck = fn(InputRef, Index<ImplementationAddresses>) -> Applies;
type ExtensionCheck = fn(ValueRef, Index<ImplementationAddresses>, u16) -> Applies;

/// The check with `account` in place of the stand-in account of an owner or an extension check.
fn with_account(applies: Applies, account: ValueRef) -> Applies {
    match applies {
        Applies::Owner { owner, discriminator, .. } => Applies::Owner { value: account, owner, discriminator },
        Applies::HasExtension { owner, extension, .. } => Applies::has_extension(account, owner, extension.get()),
        Applies::LacksExtension { owner, extension, .. } => Applies::lacks_extension(account, owner, extension.get()),
        Applies::InputPresent { .. }
        | Applies::InputAbsent { .. }
        | Applies::InputEquals { .. }
        | Applies::InputNotEquals { .. }
        | Applies::InputAtLeast { .. } => applies,
    }
}
