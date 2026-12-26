use intents_compiler::{Catalog, IdRange};
use intents_engine::{Payers, PresentSigner, Recipe};
use intents_planner::{json::base58, unmeasured_inputs};
use intents_registry_client::{
    organization_address, IMPLEMENTATION_DISCRIMINATOR, INTERFACE_DISCRIMINATOR, VERSION_DOCUMENT_OFFSET,
};
use intents_spec::{
    invocation::execute_args::ChainedInputV1,
    wire::{DocumentIdV1, DocumentKind},
    Address, BaseType, Implementation, Intent, IntentVersions, Interface, Versioned, REGISTRY_PROGRAM,
};
use serde_json::{json, Value};

use crate::amounts::{base_unit_request, AmountReview};
use crate::review::text;
use crate::Input;

#[derive(Clone, Copy)]
pub(crate) struct VersionAddresses {
    pub(crate) interface: Address,
    pub(crate) implementation: Address,
}

impl From<IntentVersions> for VersionAddresses {
    fn from(versions: IntentVersions) -> Self {
        Self { interface: versions.interface, implementation: versions.implementation }
    }
}

impl VersionAddresses {
    /// The version accounts of the documents that a compiled intent uses.
    pub(crate) fn of_documents(interface: &DocumentIdV1, implementation: &DocumentIdV1) -> Result<Self, String> {
        let version = |kind, id| intents_engine::version_address(kind, id).ok_or("the version address is invalid");

        Ok(Self {
            interface: version(DocumentKind::Interface, interface)?,
            implementation: version(DocumentKind::Implementation, implementation)?,
        })
    }

    pub(crate) fn all(self) -> [Address; 2] {
        [self.interface, self.implementation]
    }

    pub(crate) fn documents<'a>(self, input: &'a Input) -> Result<Documents<'a>, String> {
        let version = |address, discriminator: &[u8]| {
            let account = input.owned(&address, &REGISTRY_PROGRAM)?;
            if !account.data.starts_with(discriminator) {
                return Err("the registry account has another document kind".to_owned());
            }

            account.data.get(VERSION_DOCUMENT_OFFSET..).ok_or_else(|| "the version has no document".to_owned())
        };

        Ok(Documents {
            interface: version(self.interface, &INTERFACE_DISCRIMINATOR)?,
            implementation: version(self.implementation, &IMPLEMENTATION_DISCRIMINATOR)?,
        })
    }
}

pub(crate) struct Documents<'a> {
    pub(crate) interface: &'a [u8],
    pub(crate) implementation: &'a [u8],
}

impl Documents<'_> {
    /// The documents must be the ones that `request` names.
    pub(crate) fn bind_request(&self, catalog: Catalog, request: &Value) -> Result<Catalog, String> {
        let interface_id = *Interface::parse(self.interface).map_err(error)?.id();
        let implementation_id = *Implementation::parse(self.implementation).map_err(error)?.id();
        let interface = bind(&interface_id, text(request, "interface")?)?;
        let implementation = bind(&implementation_id, text(request, "implementation")?)?;
        let mut catalog = catalog
            .with_publisher(&interface, interface_id.publisher)
            .with_publisher(&implementation, implementation_id.publisher);
        catalog.insert_interface(&interface, self.interface.to_vec()).map_err(error)?;
        catalog.insert_implementation(&implementation, self.implementation.to_vec()).map_err(error)?;

        Ok(catalog)
    }
}

fn bind(id: &DocumentIdV1, reference: &str) -> Result<String, String> {
    let range = IdRange::parse(reference)?;
    let address = organization_address(&range.id.organization).map_err(error)?;
    if address != id.publisher || range.id.name_hash() != id.name_hash || !range.covers(id.version) {
        return Err(format!("the authorization names another document than {reference}"));
    }

    Ok(range.id.organization)
}

pub(crate) struct NestedRequest<'a> {
    pub(crate) expected: &'a Value,
    pub(crate) versions: VersionAddresses,
}

pub(crate) fn nested_request<'a>(
    interface: &Interface<'_>,
    intent: &Intent<'a>,
    expected: &'a Value,
) -> Result<Option<NestedRequest<'a>>, String> {
    let inputs = interface.inputs().map_err(error)?;
    let input = inputs
        .iter()
        .zip(0u8..)
        .find(|(input, _)| input.value_type().is_ok_and(|kind| kind.base == BaseType::StatedIntent));
    let Some((input, index)) = input else { return Ok(None) };
    let name = std::str::from_utf8(interface.text(input.name).map_err(error)?).map_err(error)?;
    let expected =
        expected.get("inputs").and_then(|inputs| inputs.get(name)).ok_or("the request has no stated intent")?;
    let bytes = intent.input(intents_spec::Index::<intents_spec::wire::Inputs>::new(index).into()).map_err(error)?;
    let (length, value) = bytes.split_first_chunk::<4>().ok_or("the stated intent has no length")?;
    if usize::try_from(u32::from_le_bytes(*length)).ok() != Some(value.len()) {
        return Err("the stated intent length is invalid".to_owned());
    }

    let stated = Versioned::parse(value).map_err(error)?;
    Intent::parse(stated.bytes).map_err(error)?;

    Ok(Some(NestedRequest { expected, versions: stated.versions.into() }))
}

/// What the transaction and the documents answer to a request.
pub(crate) enum Bound<T> {
    /// The review needs these accounts first.
    Fetch(Vec<Address>),
    Known(T),
}

/// An intent of the request in binary form, with every private input.
pub(crate) struct RequestedIntent {
    pub(crate) bytes: Vec<u8>,
    pub(crate) versions: VersionAddresses,
    pub(crate) chained: Vec<ChainedInputV1>,
}

impl RequestedIntent {
    pub(crate) fn signer_inputs(&self, input: &Input, payers: Payers<'_>) -> Result<Vec<PresentSigner>, String> {
        let documents = self.versions.documents(input)?;
        let unmeasured = unmeasured_inputs(&self.chained).map_err(error)?;
        let recipe =
            Recipe::parse_unmeasured(documents.interface, documents.implementation, &self.bytes, payers, unmeasured)
                .map_err(error)?;
        let signers = recipe.present_signers().map_err(error)?;

        signers.collect::<Result<_, _>>().map_err(error)
    }
}

/// Compiles the requested `intents` against the versions that the steps of the transaction name,
/// `passed`. They compile as one plan, because an intent can read an output of an earlier one.
pub(crate) fn compile_requested(
    input: &Input,
    intents: &[&Value],
    passed: &[PassedIntent<'_>],
    payers: Payers<'_>,
) -> Result<Bound<Vec<RequestedIntent>>, String> {
    let mut catalog = Catalog::default();

    for (requested, passed) in intents.iter().zip(passed) {
        catalog = match bind_intent(input, catalog, requested, passed)? {
            Bound::Fetch(addresses) => return Ok(Bound::Fetch(addresses)),
            Bound::Known(catalog) => catalog,
        };
    }

    let commands = intents.iter().map(|intent| command(intent)).collect::<Result<Vec<_>, _>>()?;
    let mut plan = match base_unit_request(input, &catalog, &plan_source(&commands, payers), payers)? {
        AmountReview::Fetch(addresses) => return Ok(Bound::Fetch(addresses)),
        AmountReview::Request(plan) => plan,
    };
    intents_check_call::set_stated_signers(&catalog, &mut plan)?;
    let source = plan.to_string();
    let compiled = catalog.compile_plan(&source).map_err(|report| report.render("the requested command", &source))?;

    let requested = compiled.intents.into_iter().map(|intent| {
        let versions =
            VersionAddresses::of_documents(&intent.interface.document_id, &intent.implementation.document_id)?;

        Ok(RequestedIntent { bytes: intent.bytes, versions, chained: intent.chained })
    });

    Ok(Bound::Known(requested.collect::<Result<_, String>>()?))
}

/// The intent of a step of the transaction and the version accounts that the step passes.
#[derive(Clone, Copy)]
pub(crate) struct PassedIntent<'a> {
    pub(crate) intent: &'a [u8],
    pub(crate) versions: IntentVersions,
}

/// Adds the documents that `passed` and its stated intent use, when they are the requested ones.
fn bind_intent(
    input: &Input,
    catalog: Catalog,
    requested: &Value,
    passed: &PassedIntent<'_>,
) -> Result<Bound<Catalog>, String> {
    let intent = Intent::parse(passed.intent).map_err(error)?;
    let versions = VersionAddresses::from(passed.versions);
    let missing = input.missing(versions.all());
    if !missing.is_empty() {
        return Ok(Bound::Fetch(missing));
    }

    let documents = versions.documents(input)?;
    let interface = Interface::parse(documents.interface).map_err(error)?;
    let catalog = documents.bind_request(catalog, requested)?;
    let Some(nested) = nested_request(&interface, &intent, requested)? else { return Ok(Bound::Known(catalog)) };
    let missing = input.missing(nested.versions.all());
    if !missing.is_empty() {
        return Ok(Bound::Fetch(missing));
    }

    nested.versions.documents(input)?.bind_request(catalog, nested.expected).map(Bound::Known)
}

/// The intent alone. `storedExecutes` is a field of the review, which `compile_plan` does not know.
fn command(requested: &Value) -> Result<Value, String> {
    let mut command = requested.as_object().cloned().ok_or("the request has no intent")?;
    command.remove("storedExecutes");

    Ok(Value::Object(command))
}

pub(crate) fn plan_source(intents: &[Value], payers: Payers<'_>) -> Value {
    json!({
        "spec": "intents@1",
        "kind": "plan",
        "payers": { "fee": base58(payers.fee), "rent": base58(payers.rent) },
        "intents": intents,
    })
}

pub(crate) fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}
