//! What the scope guard sees of each step: the digest that `guard.schedule` names, and the scope key
//! of the interface, which a timing rule of the guard's config names. A wallet compares them with the
//! config and the counter, so it knows whether a step waits for a schedule.
//!
//! The review answers them for the steps of a prepared transaction. [`guard_steps_json`] answers them
//! for a request alone, because the service cannot prepare a delayed step before its schedule: the
//! simulation runs the guard's hooks, and they refuse it.

use intents_compiler::{Catalog, IdRange, Sha256Hasher};
use intents_engine::Payers;
use intents_planner::{json::base58, LandedCall};
use intents_registry_client::organization_address;
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::registry::guard_hook::{step_digest, ChainedSourceV1};
use intents_spec::registry::scope_rule::interface_key;
use intents_spec::wire::{DocumentIdV1, DocumentKind};
use intents_spec::{Address, IntentVersions, Interface};
use serde_json::{json, Value};

use crate::amounts::{base_unit_request, AmountReview, ExactVersion};
use crate::request_documents::{error, plan_source, Bound, RequestedIntent, VersionAddresses};
use crate::review::address;
use crate::Input;

/// The guard's view of one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GuardStep {
    pub(crate) digest: [u8; 32],
    pub(crate) interface_key: [u8; 32],
}

impl GuardStep {
    pub(crate) fn json(&self) -> Value {
        json!({
            "digest": base58(&Address(self.digest)),
            "interfaceKey": base58(&Address(self.interface_key)),
        })
    }
}

/// What the digest of one step covers, and the interface whose key a timing rule names.
struct StepIdentity<'a> {
    intent: &'a [u8],
    versions: IntentVersions,
    interface: DocumentIdV1,
    chained: Vec<ChainedInputV1>,
}

/// The guard's view of each step, in step order. A chained input names an earlier step, so the
/// digests follow the steps.
fn guard_steps_of<'a>(steps: impl IntoIterator<Item = StepIdentity<'a>>) -> Result<Vec<GuardStep>, String> {
    let mut guarded: Vec<GuardStep> = Vec::new();
    for step in steps {
        let sources = step.chained.iter().map(|reference| {
            let source = guarded.get(usize::from(reference.step)).ok_or("a chained input names no earlier step")?;

            Ok(ChainedSourceV1 {
                input: reference.input.into(),
                output: reference.output.into(),
                source_digest: source.digest,
            })
        });
        let sources = sources.collect::<Result<Vec<_>, &str>>()?;

        guarded.push(GuardStep {
            digest: step_digest::<Sha256Hasher>(step.intent, &step.versions, &sources),
            interface_key: interface_scope_key(&step.interface),
        });
    }

    Ok(guarded)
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

        Ok(StepIdentity { intent: step.intent(), versions, interface, chained: step.chained_inputs() })
    });

    guard_steps_of(identities.collect::<Result<Vec<_>, String>>()?)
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
            chained: intent.chained.clone(),
        })
    });

    guard_steps_of(identities.collect::<Result<Vec<_>, String>>()?).map(Bound::Known)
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
