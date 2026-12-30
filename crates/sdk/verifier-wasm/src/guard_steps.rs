//! What the scope guard sees of each reviewed step: the digest that `guard.schedule` names, and the
//! scope key of the interface, which a timing rule of the guard's config names. A wallet compares
//! them with the config and the counter, so it knows whether the step waits for a schedule.

use intents_compiler::Sha256Hasher;
use intents_planner::{json::base58, LandedCall};
use intents_spec::registry::guard_hook::{step_digest, ChainedSourceV1};
use intents_spec::registry::scope_rule::interface_key;
use intents_spec::{wire::DocumentIdV1, Implementation, Interface};
use serde_json::{json, Value};

use crate::request_documents::{error, RequestedIntent};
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
            "digest": base58(&intents_spec::Address(self.digest)),
            "interfaceKey": base58(&intents_spec::Address(self.interface_key)),
        })
    }
}

/// The guard's view of each step, in step order. A chained input names an earlier step, so the
/// digests follow the steps.
pub(crate) fn guard_steps(
    input: &Input,
    steps: &[LandedCall<'_>],
    requested: &[RequestedIntent],
) -> Result<Vec<GuardStep>, String> {
    let mut guarded: Vec<GuardStep> = Vec::with_capacity(steps.len());
    for (step, whole) in steps.iter().zip(requested) {
        let documents = whole.versions.documents(input)?;
        let interface = *Interface::parse(documents.interface).map_err(error)?.id();
        let implementation = *Implementation::parse(documents.implementation).map_err(error)?.id();
        let sources = step.chained_inputs().into_iter().map(|reference| {
            let source = guarded.get(usize::from(reference.step)).ok_or("a chained input names no earlier step")?;

            Ok(ChainedSourceV1 {
                input: reference.input.into(),
                output: reference.output.into(),
                source_digest: source.digest,
            })
        });
        let sources = sources.collect::<Result<Vec<_>, &str>>()?;

        guarded.push(GuardStep {
            digest: step_digest::<Sha256Hasher>(step.intent(), &[interface, implementation], &sources),
            interface_key: interface_scope_key(&interface),
        });
    }

    Ok(guarded)
}

/// The scope key of the interface at its major version, which a timing rule names.
pub(crate) fn interface_scope_key(interface: &DocumentIdV1) -> [u8; 32] {
    interface_key::<Sha256Hasher>(&interface.publisher, &interface.name_hash, interface.version.major.get())
}
