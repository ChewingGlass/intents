use sdp_intents_spec::wire::{
    AppliesV1, PoolRefV1, SemverV1, DECLARATIONS_MINOR, ENSURE_MINOR, GUARANTEES_MINOR, IMPLEMENTATION_INPUTS_MINOR,
};
use sdp_intents_spec::{AppliesKind, Implementation, Interface, SpecError, ValueRef};
use serde_json::Value;

use super::json::{hex, non_empty, object, sparse_object, utf8};
use super::names::Names;
use super::post_condition::post_condition;
use super::{document_name, DecompileError, Organizations};
use crate::implementation::{cluster_text, Later};

/// An implementation, with the names that its references resolve to. The steps that read the
/// recipe are methods in `recipe.rs`, `accounts.rs`, and `programs.rs`.
pub(super) struct Document<'d, 'n> {
    pub(super) view: Implementation<'d>,
    pub(super) interface: Interface<'d>,
    pub(super) names: &'n Names<'d>,
    pub(super) organizations: &'n Organizations,
}

pub(super) fn account_names(view: &Implementation<'_>) -> Result<Vec<String>, DecompileError> {
    view.accounts()?
        .iter()
        .map(|account| view.text(account.name).map_err(DecompileError::from).and_then(utf8).map(str::to_owned))
        .collect()
}

pub fn decompile_implementation(
    bytes: &[u8],
    interface: &[u8],
    organizations: &Organizations,
) -> Result<Value, DecompileError> {
    let view = Implementation::parse(bytes)?;
    let interface = Interface::parse(interface)?;
    let implements = implements(&view, &interface, organizations)?;

    if !view.literals()?.is_empty() && view.computed_outputs()?.is_empty() && view.binding_inputs()?.is_empty() {
        return Err(DecompileError::Unrepresentable("a literals table"));
    }

    let names = Names::new(&interface, account_names(&view)?, view.addresses()?)?.with_implementation(&view)?;
    let document = Document { view, interface, names: &names, organizations };
    let spec_1_2 = !view.names()?.is_empty() || view.stated_payer()?.is_some();
    let spec_1_3 = !(view.events()?.is_empty() && view.landed()?.is_empty() && view.outcomes()?.is_empty());
    let spec_1_6 = !view.computed_outputs()?.is_empty();
    let spec_1_7 = !view.read_bindings()?.is_empty();
    let spec_1_8 = view.spec_minor() >= GUARANTEES_MINOR;
    let spec_1_9 = view.spec_minor() >= DECLARATIONS_MINOR;
    let spec_1_10 = view.stated_signers()?.is_some();
    let spec_1_12 = view.spec_minor() >= ENSURE_MINOR;
    let spec_1_14 = view.spec_minor() >= IMPLEMENTATION_INPUTS_MINOR;
    let later = Later { spec_1_2, spec_1_3, spec_1_6, spec_1_7, spec_1_8, spec_1_9, spec_1_10, spec_1_12, spec_1_14 };
    let spec = later.spec(view.recipe()?);
    let labels: Vec<Value> = view
        .names()?
        .iter()
        .map(|name| {
            Ok(object([
                ("address", document.address_source(name.address()?)?),
                ("label", Value::from(names.template(view.name_label(name)?)?)),
            ]))
        })
        .collect::<Result<_, DecompileError>>()?;

    let reads = super::own_inputs::read_bindings(&view, &names, organizations)?;
    let own_inputs = super::own_inputs::own_inputs(&view, &names)?;

    let applies: Vec<Value> = view
        .applies()?
        .iter()
        .zip(0u8..)
        .map(|(applies, index)| {
            let message = view.applies_message(index)?.map(utf8).transpose()?;

            applies_hint(applies, message, &names)
        })
        .collect::<Result<_, _>>()?;

    let post_conditions: Vec<Value> = view
        .post_conditions()?
        .iter()
        .map(|condition| {
            let message = (condition.message != PoolRefV1::default())
                .then(|| view.post_condition_message(condition))
                .transpose()?;

            post_condition(condition, message, &names)
        })
        .collect::<Result<_, _>>()?;

    Ok(sparse_object([
        ("spec", Some(Value::from(spec))),
        ("kind", Some(Value::from("implementation"))),
        ("id", Some(Value::from(document_name(view.id(), view.name()?, organizations)?))),
        ("version", Some(Value::from(view.id().version.to_string()))),
        ("cluster", Some(Value::from(cluster_text(view.cluster())))),
        ("implements", Some(Value::from(implements))),
        ("inputs", non_empty(own_inputs)),
        ("reads", (!reads.is_empty()).then(|| Value::Object(reads.into_iter().collect()))),
        ("applies", non_empty(applies)),
        ("message", Some(Value::from(names.template(view.message()?)?))),
        ("events", document.events()?),
        ("recipe", Some(document.recipe()?)),
        ("landed", document.landed()?),
        ("postConditions", non_empty(post_conditions)),
        ("names", non_empty(labels)),
        ("funderSlots", document.funder_slots()?),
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
    let name = sdp_intents_spec::token::EXTENSION_TYPES
        .iter()
        .find(|(_, known)| *known == extension)
        .map(|(name, _)| *name)
        .ok_or(SpecError::BadCode)?;

    Ok(object([("account", account), ("owner", owner), (key, Value::from(name))]))
}

fn applies_hint(applies: &AppliesV1, message: Option<&str>, names: &Names<'_>) -> Result<Value, DecompileError> {
    let value = Value::from(names.reference(ValueRef::try_from(applies.value)?)?);
    let address = || names.address(applies.owner).map(Value::from);
    let bound = || Value::from(applies.bound().to_string());

    let hint = match AppliesKind::try_from(applies.kind)? {
        AppliesKind::Owner => {
            let length = usize::from(applies.discriminator_len);
            let discriminator = applies.discriminator.get(..length).ok_or(SpecError::BadCode)?;

            sparse_object([
                ("account", Some(value)),
                ("owner", Some(Value::from(names.address(applies.owner)?))),
                ("discriminator", (!discriminator.is_empty()).then(|| Value::from(hex(discriminator)))),
            ])
        }
        AppliesKind::InputPresent => object([("value", value), ("present", Value::Bool(true))]),
        AppliesKind::InputAbsent => object([("value", value), ("present", Value::Bool(false))]),
        AppliesKind::InputEquals => object([("value", value), ("equals", address()?)]),
        AppliesKind::InputNotEquals => object([("value", value), ("notEquals", address()?)]),
        AppliesKind::InputAtLeast => object([("value", value), ("atLeast", bound())]),
        AppliesKind::InputAtMost => object([("value", value), ("atMost", bound())]),
        AppliesKind::HasExtension => extension_hint(value, address()?, "extension", applies.extension())?,
        AppliesKind::LacksExtension => extension_hint(value, address()?, "withoutExtension", applies.extension())?,
        AppliesKind::OptionEquals => {
            let check = applies.option_equals()?;

            object([
                ("account", value),
                ("owner", address()?),
                ("offset", Value::from(check.offset.to_string())),
                ("optionEquals", Value::from(names.reference(check.input)?)),
            ])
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
