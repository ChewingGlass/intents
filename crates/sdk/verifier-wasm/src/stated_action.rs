//! The action that a schedule states, read back from the schedule's instruction data. The counter
//! holds only the action's digest, and the transaction that scheduled it holds the action, so a
//! wallet on any device can say what waits and run it. The input's message is JSON:
//! `{ "action": base64 }`, the stated value that `guard.schedule` passed to the guard. The answer is
//! `{ "intent": { interface, implementation, inputs }, "digest": base58 }`, with exact versions and
//! inputs in base units, as a plan request writes an intent.

use base64::Engine as _;
use intents_compiler::{decompile_intent, IntentDocumentBytes, Organizations, Sha256Hasher};
use intents_planner::json::base58;
use intents_registry_client::{organization_address, OrganizationView, REGISTRY_PROGRAM};
use intents_spec::registry::guard_hook::step_digest;
use intents_spec::{Address, Implementation, Interface, Versioned};
use serde_json::{json, Value};

use crate::request_documents::{error, Bound, VersionAddresses};
use crate::review::text;
use crate::Input;

pub(crate) fn stated_action_json(bytes: &[u8]) -> Value {
    match Input::parse(bytes).map_err(error).and_then(|input| stated_action(&input)) {
        Ok(Bound::Fetch(addresses)) => json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() }),
        Ok(Bound::Known(answer)) => answer,
        Err(message) => json!({ "error": { "code": "statedAction", "message": message } }),
    }
}

fn stated_action(input: &Input) -> Result<Bound<Value>, String> {
    let request: Value = serde_json::from_slice(&input.message).map_err(error)?;
    let value = base64::engine::general_purpose::STANDARD.decode(text(&request, "action")?).map_err(error)?;
    let stated = Versioned::parse(&value).map_err(error)?;
    let versions = VersionAddresses::from(stated.versions);
    let missing = input.missing(versions.all());
    if !missing.is_empty() {
        return Ok(Bound::Fetch(missing));
    }

    let documents = versions.documents(input)?;
    let publishers = [
        Interface::parse(documents.interface).map_err(error)?.id().publisher,
        Implementation::parse(documents.implementation).map_err(error)?.id().publisher,
    ];
    let missing = input.missing(publishers);
    if !missing.is_empty() {
        return Ok(Bound::Fetch(missing));
    }

    let organizations: Organizations =
        publishers.iter().map(|publisher| organization(input, publisher)).collect::<Result<_, String>>()?;
    let bytes = IntentDocumentBytes { interface: documents.interface, implementation: documents.implementation };
    let intent = decompile_intent(stated.bytes, bytes, &organizations).map_err(error)?;
    let digest = step_digest::<Sha256Hasher>(stated.bytes, &stated.versions, &[]);

    Ok(Bound::Known(json!({ "intent": intent, "digest": base58(&Address(digest)) })))
}

/// The name of the organization at `publisher`, which must be the account of that name.
fn organization(input: &Input, publisher: &Address) -> Result<(Address, String), String> {
    let account = input.owned(publisher, &REGISTRY_PROGRAM)?;
    let name = OrganizationView::parse(&account.data).map_err(error)?.name().map_err(error)?.to_owned();
    if organization_address(&name).map_err(error)? != *publisher {
        return Err("the organization account names another organization".to_owned());
    }

    Ok((*publisher, name))
}
