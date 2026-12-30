//! The simulation of a compiled message, for the reason of a failure that its sender states without
//! logs.

use serde_json::json;

use intents_check_call::vector::VectorPrograms;
use intents_client::json::from_base58;
use intents_client::message::{LookupTable, WireMessage};
use intents_planner::{Account, AccountMap, FixedMessage, PlanError, ReturnData, Simulation, SimulationResult};
use intents_spec::{Address, REGISTRY_PROGRAM};
use intents_vector_text::VectorTextError;

use crate::failed_program::{failed_program, FailureReason};
use crate::{ErrorCode, Service, ServiceError};

pub(crate) struct FailedRun {
    pub error: String,
    pub logs: Vec<String>,
    /// The text that a registry check returned, when the registry set the last return data.
    pub rendered: Option<String>,
    pub programs: VectorPrograms,
}

impl From<FailedRun> for ServiceError {
    fn from(failed: FailedRun) -> Self {
        match (failed.text_changed(), failed.rendered) {
            (true, Some(rendered)) => Self {
                details: json!({ "logs": failed.logs, "rendered": rendered }),
                ..Self::refused(ErrorCode::Plan, TEXT_CHANGED)
            },
            (_, _) => PlanError::Simulation { error: failed.error, logs: failed.logs }.into(),
        }
    }
}

/// A text verifier refuses the owner's signature after the service checked it over the previewed
/// text, so the chain rendered another text.
const TEXT_CHANGED: &str = "The chain renders a different text than the one that you signed, so your signature does \
     not cover it. `rendered` holds the text that the chain renders. Prepare the text again.";

impl FailedRun {
    /// Whether a text verifier refused the owner's signature over the text that the registry returned.
    pub(crate) fn text_changed(&self) -> bool {
        let Some(failed) = failed_program(&self.logs).filter(|_| self.rendered.is_some()) else { return false };
        let verifier = from_base58(failed.program)
            .is_some_and(|program| program == self.programs.ed25519 || program == self.programs.mldsa44);
        let wrong_signature = VectorTextError::WrongSignature.code();

        verifier && matches!(failed.reason, FailureReason::Custom { code, .. } if code == wrong_signature)
    }
}

/// `None` when `message` runs, and when the simulation gives no answer.
pub(crate) async fn failed_run(service: &Service, message: &WireMessage, tables: &[LookupTable]) -> Option<FailedRun> {
    failed_run_over(service, message, tables, Vec::new()).await
}

/// [`failed_run`] where each account of `state` starts in that state, such as after the transactions
/// that land before `message`.
pub(crate) async fn failed_run_over(
    service: &Service,
    message: &WireMessage,
    tables: &[LookupTable],
    state: Vec<(Address, Account)>,
) -> Option<FailedRun> {
    let transaction = message.decode(tables).ok()?;
    let lookup_tables = tables.iter().map(|table| table.address).collect();
    let fixed = FixedMessage { bytes: message.bytes().to_vec(), lookup_tables };
    let simulation = Simulation { transaction, observe: Vec::new(), fixed: Some(fixed), state };
    let SimulationResult { error, logs, return_data, .. } =
        service.chain.simulate(&simulation, &AccountMap::default()).await.ok()?;
    let rendered = return_data
        .filter(|returned: &ReturnData| returned.program == REGISTRY_PROGRAM)
        .and_then(|returned| String::from_utf8(returned.data).ok());
    let programs = VectorPrograms::for_cluster(service.cluster);

    error.map(|error| FailedRun { error, logs, rendered, programs })
}

#[cfg(test)]
mod tests {
    use intents_client::json::base58;
    use intents_spec::chain::cluster::Cluster;

    use super::*;

    fn failed(code: &str, rendered: Option<&str>) -> FailedRun {
        let programs = VectorPrograms::for_cluster(Cluster::Devnet);
        let verifier = base58(&programs.ed25519);
        let logs = [
            format!("Program {verifier} invoke [1]"),
            format!("Program {} invoke [2]", base58(&REGISTRY_PROGRAM)),
            format!("Program {} success", base58(&REGISTRY_PROGRAM)),
            format!("Program {verifier} failed: custom program error: {code}"),
        ];

        FailedRun {
            error: "InstructionError(0, Custom(2))".to_owned(),
            logs: logs.to_vec(),
            rendered: rendered.map(str::to_owned),
            programs,
        }
    }

    /// The service checked the owner's signature over the previewed text, so a verifier that refuses
    /// it after the registry returned a text means that the chain renders another text.
    #[test]
    fn a_refused_signature_over_a_returned_text_says_that_the_text_changed() {
        let changed = ServiceError::from(failed("0x2", Some("org/transfer@1.0.0\n\ntransfer 2 SOL")));

        assert_eq!(changed.message, TEXT_CHANGED);
        assert_eq!(changed.details["rendered"], "org/transfer@1.0.0\n\ntransfer 2 SOL");

        for other in [failed("0x2", None), failed("0x1", Some("text"))] {
            assert_ne!(ServiceError::from(other).message, TEXT_CHANGED);
        }
    }
}
