//! What the scope guard sees of each step: the scope key of its interface, which a timing rule of
//! the guard's config names, and the action that a schedule must state for it. A wallet compares
//! them with the config and with the actions in the counter, so it knows whether a step waits.
//!
//! The review answers them for the steps of a prepared transaction. [`guard_steps_json`] answers them
//! for a request alone, because the service cannot prepare a delayed step before its schedule: the
//! simulation runs the guard's hooks, and they refuse it.

use base64::Engine as _;
use intents_compiler::{Catalog, IdRange, Sha256Hasher};
use intents_engine::Payers;
use intents_planner::{json::base58, LandedCall};
use intents_registry_client::organization_address;
use intents_spec::registry::scope_rule::interface_key;
use intents_spec::wire::{DocumentIdV1, DocumentKind};
use intents_spec::{Address, IntentVersions, Interface, Versioned};
use serde_json::{json, Value};

use crate::amounts::{base_unit_request, AmountReview, ExactVersion};
use crate::request_documents::{error, plan_source, Bound, RequestedIntent, VersionAddresses};
use crate::review::address;
use crate::Input;

/// The guard's view of one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GuardStep {
    pub(crate) interface_key: [u8; 32],
    /// The stated action ([`Versioned`]) that a schedule of this step holds. A step that reads an
    /// earlier step has none, because the guard never runs it on a schedule.
    pub(crate) action: Option<Vec<u8>>,
}

impl GuardStep {
    pub(crate) fn json(&self) -> Value {
        let action = self.action.as_ref().map(|action| base64::engine::general_purpose::STANDARD.encode(action));

        json!({ "interfaceKey": base58(&Address(self.interface_key)), "action": action })
    }
}

/// What the guard reads of one step.
struct StepIdentity<'a> {
    intent: &'a [u8],
    versions: IntentVersions,
    interface: DocumentIdV1,
    chained: bool,
}

impl StepIdentity<'_> {
    fn guard_step(&self) -> GuardStep {
        let action = Versioned { versions: self.versions, bytes: self.intent };

        GuardStep {
            interface_key: interface_scope_key(&self.interface),
            action: (!self.chained).then(|| action.to_vec()),
        }
    }
}

/// The guard's view of each step of a reviewed transaction.
pub(crate) fn guard_steps(
    input: &Input,
    steps: &[LandedCall<'_>],
    requested: &[RequestedIntent],
) -> Result<Vec<GuardStep>, String> {
    let identities = steps.iter().zip(requested).map(|(step, whole)| {
        let interface = *Interface::parse(whole.versions.documents(input)?.interface).map_err(error)?.id();
        let versions =
            IntentVersions { interface: whole.versions.interface, implementation: whole.versions.implementation };

        Ok(StepIdentity { intent: step.intent(), versions, interface, chained: !step.chained_inputs().is_empty() })
    });

    identities.map(|identity| identity.map(|identity| identity.guard_step())).collect()
}

/// The scope key of the interface at its major version, which a timing rule names.
pub(crate) fn interface_scope_key(interface: &DocumentIdV1) -> [u8; 32] {
    interface_key::<Sha256Hasher>(&interface.publisher, &interface.name_hash, interface.version.major.get())
}

/// The scope key of an interface that the input names as `{ "interface": "<id>@^<major>" }`, so a
/// page can name the action of each timing rule. The answer is `{ "key": base58 }`.
pub(crate) fn interface_key_json(bytes: &[u8]) -> Value {
    let key = || -> Result<[u8; 32], String> {
        let request: Value = serde_json::from_slice(bytes).map_err(error)?;
        let range = IdRange::parse(crate::review::text(&request, "interface")?)?;
        let publisher = organization_address(&range.id.organization).map_err(error)?;

        Ok(interface_scope_key(&range.id.document_id(publisher, range.lowest)))
    };

    match key() {
        Ok(key) => json!({ "key": base58(&Address(key)) }),
        Err(message) => json!({ "error": { "code": "interfaceKey", "message": message } }),
    }
}

/// The guard's view of each intent of a request, whose intents name exact versions. The input's
/// message is JSON: `{ "intents": [...], "feePayer": <address>, "rentPayer": <address> }`.
pub(crate) fn guard_steps_json(bytes: &[u8]) -> Value {
    match Input::parse(bytes).map_err(error).and_then(|input| requested_guard_steps(&input)) {
        Ok(Bound::Fetch(addresses)) => json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() }),
        Ok(Bound::Known(steps)) => json!({ "guardSteps": steps.iter().map(GuardStep::json).collect::<Vec<_>>() }),
        Err(message) => json!({ "error": { "code": "guardSteps", "message": message } }),
    }
}

fn requested_guard_steps(input: &Input) -> Result<Bound<Vec<GuardStep>>, String> {
    let request: Value = serde_json::from_slice(&input.message).map_err(error)?;
    let [fee, rent] = [address(&request, "feePayer")?, address(&request, "rentPayer")?];
    let intents = request.get("intents").and_then(Value::as_array).ok_or("the request has no intents")?;
    let catalog = match exact_catalog(input, intents)? {
        Bound::Fetch(addresses) => return Ok(Bound::Fetch(addresses)),
        Bound::Known(catalog) => catalog,
    };
    let payers = Payers { fee: &fee, rent: &rent };
    let mut plan = match base_unit_request(input, &catalog, &plan_source(intents, payers), payers)? {
        AmountReview::Fetch(addresses) => return Ok(Bound::Fetch(addresses)),
        AmountReview::Request(plan) => plan,
    };
    intents_check_call::set_stated_signers(&catalog, &mut plan)?;
    let source = plan.to_string();
    let compiled = catalog.compile_plan(&source).map_err(|report| report.render("the requested command", &source))?;
    let identities = compiled.intents.iter().map(|intent| {
        let versions =
            VersionAddresses::of_documents(&intent.interface.document_id, &intent.implementation.document_id)?;

        Ok(StepIdentity {
            intent: &intent.bytes,
            versions: IntentVersions { interface: versions.interface, implementation: versions.implementation },
            interface: intent.interface.document_id,
            chained: !intent.chained.is_empty(),
        })
    });

    identities
        .map(|identity| identity.map(|identity| identity.guard_step()))
        .collect::<Result<_, _>>()
        .map(Bound::Known)
}

/// The catalog of the exact versions that `intents` name, read from their version accounts.
fn exact_catalog(input: &Input, intents: &[Value]) -> Result<Bound<Catalog>, String> {
    let named = intents.iter().map(|intent| {
        let interface = ExactVersion::of(intent, "interface", DocumentKind::Interface)?;
        let implementation = ExactVersion::of(intent, "implementation", DocumentKind::Implementation)?;

        Ok([interface, implementation])
    });
    let named = named.collect::<Result<Vec<_>, String>>()?;
    let missing = input.missing(named.iter().flatten().map(|version| version.address));
    if !missing.is_empty() {
        return Ok(Bound::Fetch(missing));
    }

    let mut catalog = Catalog::default();
    let mut loaded_versions: Vec<Address> = Vec::new();
    for [interface, implementation] in named {
        if loaded_versions.contains(&implementation.address) {
            continue;
        }

        loaded_versions.push(implementation.address);
        let versions = VersionAddresses { interface: interface.address, implementation: implementation.address };
        let documents = versions.documents(input)?;
        catalog = catalog
            .with_publisher(&interface.organization, interface.id.publisher)
            .with_publisher(&implementation.organization, implementation.id.publisher);
        let loaded = catalog.insert_interface(&interface.organization, documents.interface.to_vec()).map_err(error)?;
        if loaded.document_id != interface.id {
            return Err("the registry account holds another interface version".to_owned());
        }

        let loaded = catalog
            .insert_implementation(&implementation.organization, documents.implementation.to_vec())
            .map_err(error)?;
        if loaded.document_id != implementation.id {
            return Err("the registry account holds another implementation version".to_owned());
        }
    }

    Ok(Bound::Known(catalog))
}
