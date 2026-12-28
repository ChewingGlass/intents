use intents_spec::wire::SemverV1;
use intents_spec::AppliesV1;
use intents_spec::{Applies, Implementation, Interface, Runs, SpecError};
use serde_json::Value;

use super::json::{non_empty, object, sparse_object, utf8};
use super::names::{AddressTable, Names};
use super::post_condition::post_condition;
use super::{document_name, DecompileError, Organizations};
use crate::encoding::to_hex;
use crate::envelope::SPEC;
use crate::implementation::{cluster_text, RUNS};
use crate::reader::name_of;

/// An implementation, with the names that its references resolve to. The steps that read the
/// recipe are methods in `recipe.rs`, `accounts.rs`, and `programs.rs`.
pub(super) struct Document<'d, 'n> {
    pub(super) view: Implementation<'d>,
    pub(super) names: &'n Names<'d>,
    pub(super) organizations: &'n Organizations,
}

pub(super) fn account_names(view: &Implementation<'_>) -> Result<Vec<String>, DecompileError> {
    view.accounts()?
        .iter()
        .map(|account| view.text(account.name).map_err(DecompileError::from).and_then(utf8).map(str::to_owned))
        .collect()
}

/// Whether a postcondition's amount is a literal, such as the `"0"` of an outflow that sends nothing.
fn names_a_literal_bound(view: &Implementation<'_>) -> Result<bool, SpecError> {
    let names_literal = |condition: &intents_spec::PostConditionV1| {
        condition
            .decode()
            .is_ok_and(|check| check.amount().is_some_and(|amount| amount.implementation_literal().is_some()))
    };

    Ok(view.implementation_post_conditions()?.iter().any(names_literal))
}

pub fn decompile_implementation(
    bytes: &[u8],
    interface: &[u8],
    organizations: &Organizations,
) -> Result<Value, DecompileError> {
    let view = Implementation::parse(bytes)?;
    let interface = Interface::parse(interface)?;
    let implements = implements(&view, &interface, organizations)?;

    if !view.implementation_literals()?.is_empty()
        && view.computed_outputs()?.is_empty()
        && view.read_bindings()?.iter().all(|binding| binding.inputs.count() == 0)
        && !names_a_literal_bound(&view)?
    {
        return Err(DecompileError::Unrepresentable("a literals table"));
    }

    let names =
        Names::new(&interface, account_names(&view)?, AddressTable::Implementation(view.implementation_addresses()?))?
            .with_implementation(&view)?;
    let document = Document { view, names: &names, organizations };
    let labels: Vec<Value> = view
        .names()?
        .iter()
        .map(|name| {
            Ok(object([
                ("address", document.address_source(name.address()?.into())?),
                ("label", Value::from(names.template(view.name_label(name)?)?)),
            ]))
        })
        .collect::<Result<_, DecompileError>>()?;

    let reads = super::own_inputs::read_bindings(&view, &names, organizations)?;
    let own_inputs = super::own_inputs::own_inputs(&view, &names)?;

    let applies: Vec<Value> = view
        .applies_checks()?
        .iter()
        .zip((0u8..).map(intents_spec::Index::new))
        .map(|(applies, index)| {
            let message = view.applies_message(index)?.map(utf8).transpose()?;

            applies_hint(applies, message, &names)
        })
        .collect::<Result<_, _>>()?;

    let amounts: Vec<Option<u128>> = (0u8..)
        .zip(view.implementation_literals()?)
        .map(|(index, _)| view.literal_amount(intents_spec::Index::new(index)).ok())
        .collect();
    let post_conditions: Vec<Value> = view
        .implementation_post_conditions()?
        .iter()
        .map(|condition| post_condition(condition, &names, &amounts))
        .collect::<Result<_, _>>()?;

    Ok(sparse_object([
        ("spec", Some(Value::from(SPEC))),
        ("kind", Some(Value::from("implementation"))),
        ("id", Some(Value::from(document_name(view.id(), view.name()?, organizations)?))),
        ("version", Some(Value::from(view.id().version.to_string()))),
        ("cluster", Some(Value::from(cluster_text(view.cluster())))),
        ("implements", Some(Value::from(implements))),
        ("restrictions", Some(crate::restrictions::json(&crate::restrictions::of_view(&view)?))),
        (
            "runs",
            Some(view.runs()?)
                .filter(|runs| *runs != Runs::Execute)
                .and_then(|runs| name_of(&RUNS, &runs))
                .map(Value::from),
        ),
        ("inputs", non_empty(own_inputs)),
        ("reads", (!reads.is_empty()).then(|| Value::Object(reads.into_iter().collect()))),
        ("applies", non_empty(applies)),
        ("message", Some(Value::from(names.template(view.message()?)?))),
        ("recipe", Some(document.recipe()?)),
        ("measured", document.measured_outputs()?),
        ("postConditions", non_empty(post_conditions)),
        ("names", non_empty(labels)),
        ("accountKinds", document.account_kinds()?),
        ("statedSigners", document.stated_signers()?),
    ]))
}

/// `chewing.glass/token.transfer@^1`. The range is the shortest caret range whose lowest version is
/// the one that the implementation holds.
fn implements(
    view: &Implementation<'_>,
    interface: &Interface<'_>,
    organizations: &Organizations,
) -> Result<String, DecompileError> {
    let implements = view.implements();
    let interface_id = interface.id();
    let same_interface =
        implements.publisher == interface_id.publisher && implements.name_hash == interface_id.name_hash;

    if !same_interface || !implements.version.caret_accepts(interface_id.version) {
        return Err(DecompileError::WrongInterface);
    }

    let id = document_name(implements, interface.name()?, organizations)?;

    Ok(format!("{id}@^{}", caret(implements.version)))
}

pub(super) fn caret(lowest: SemverV1) -> String {
    match (lowest.major.get(), lowest.minor.get(), lowest.patch.get()) {
        (major, 0, 0) => format!("{major}"),
        (major, minor, 0) => format!("{major}.{minor}"),
        _ => lowest.to_string(),
    }
}

fn extension_hint(account: Value, owner: Value, key: &str, extension: u16) -> Result<Value, DecompileError> {
    let name = intents_spec::chain::token::EXTENSION_TYPES
        .iter()
        .find(|(_, known)| *known == extension)
        .map(|(name, _)| *name)
        .ok_or(SpecError::BadCode)?;

    Ok(object([("account", account), ("owner", owner), (key, Value::from(name))]))
}

fn applies_hint(applies: &AppliesV1, message: Option<&str>, names: &Names<'_>) -> Result<Value, DecompileError> {
    let applies = applies.applies()?;
    let value = Value::from(names.reference(applies.subject())?);
    let address = |index| names.address(index).map(Value::from);

    let hint = match applies {
        Applies::Owner { owner, discriminator, .. } => {
            let discriminator = discriminator.prefix()?;

            sparse_object([
                ("account", Some(value)),
                ("owner", Some(address(owner)?)),
                ("discriminator", (!discriminator.is_empty()).then(|| Value::from(to_hex(discriminator)))),
            ])
        }
        Applies::InputPresent { .. } => object([("value", value), ("present", Value::Bool(true))]),
        Applies::InputAbsent { .. } => object([("value", value), ("present", Value::Bool(false))]),
        Applies::InputEquals { address: equals, .. } => object([("value", value), ("equals", address(equals)?)]),
        Applies::InputNotEquals { address: equals, .. } => object([("value", value), ("notEquals", address(equals)?)]),
        Applies::InputAtLeast { bound, .. } => {
            object([("value", value), ("atLeast", Value::from(bound.get().to_string()))])
        }
        Applies::HasExtension { owner, extension, .. } => {
            extension_hint(value, address(owner)?, "extension", extension.get())?
        }
        Applies::LacksExtension { owner, extension, .. } => {
            extension_hint(value, address(owner)?, "withoutExtension", extension.get())?
        }
    };

    Ok(match (hint, message) {
        (Value::Object(mut fields), Some(message)) => {
            fields.insert("message".to_owned(), Value::from(message));
            Value::Object(fields)
        }
        (hint, _) => hint,
    })
}
