//! Each refusal as JSON: `{ "error": { "code", "message", "details" } }`. The code is stable, and
//! the message is for people.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use base64::Engine;
use sdp_intents_chain::ChainError;
use sdp_intents_client::{ClientError, MessageError};
use sdp_intents_compiler::diagnostic::Report;
use sdp_intents_planner::{PlanError, Simulation, VerifyError};

#[derive(Debug)]
pub struct ServiceError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub details: Value,
}

impl ServiceError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into(), details: Value::Null }
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalidRequest", message)
    }

    /// The request names something that the registry refuses, such as a removed version.
    pub fn refused(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, message)
    }

    pub fn not_found(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, code, message)
    }

    pub(crate) fn confirmed_read(signature: &str, error: impl core::fmt::Display) -> Self {
        Self {
            details: json!({ "signature": signature, "confirmed": true }),
            ..Self::new(
                StatusCode::BAD_GATEWAY,
                "confirmedRead",
                format!("The transaction confirmed, but its account refresh failed: {error}"),
            )
        }
    }

    /// A plan error after `simulation` ran. A failed simulation also gives the base64 message that
    /// ran, so a person can simulate it again, such as in the Explorer's inspector.
    pub(crate) fn simulated(error: PlanError, simulation: &Simulation) -> Self {
        let failed = matches!(error, PlanError::Simulation { .. });
        let mut refusal = Self::from(error);
        let message = sdp_intents_client::rpc::simulation_transaction(simulation)
            .map(|transaction| base64::engine::general_purpose::STANDARD.encode(transaction.message.serialize()));

        if let (true, Ok(message), Value::Object(details)) = (failed, message, &mut refusal.details) {
            details.insert("message".to_owned(), Value::String(message));
        }

        refusal
    }

    /// A registry document that does not read, such as one of a kind that the service does not know.
    pub fn bad_document(error: impl core::fmt::Display) -> Self {
        Self::refused("badDocument", error.to_string())
    }

    /// Each finding of the compiler, rendered against the request.
    pub fn compile(report: &Report, text: &str) -> Self {
        let findings: Vec<Value> = report
            .diagnostics
            .iter()
            .map(|finding| json!({ "pointer": finding.pointer, "message": finding.message, "help": finding.help }))
            .collect();

        Self {
            details: json!({ "findings": findings, "rendered": report.render("request", text) }),
            ..Self::refused("invalidIntent", "the request does not compile against the registry's documents")
        }
    }
}

impl From<ChainError> for ServiceError {
    fn from(error: ChainError) -> Self {
        match error {
            ChainError::BudgetExceeded { .. } => Self::refused("rpcBudget", error.to_string()),
            ChainError::Rpc(_) | ChainError::Decode(_) => Self::new(StatusCode::BAD_GATEWAY, "rpc", error.to_string()),
        }
    }
}

/// The code of a plan over a transaction's or a message's limit. A flow then packs fewer steps.
pub const DOES_NOT_FIT: &str = "doesNotFit";

/// A failed simulation also gives the program logs, which name the instruction and the reason. A
/// builder's refusal also gives its own code, so a client can act on the code without the text.
impl From<PlanError> for ServiceError {
    fn from(error: PlanError) -> Self {
        match &error {
            PlanError::Simulation { logs, .. } => {
                let registry = crate::registry_errors::registry_refusal(logs)
                    .map(|refused| format!("The registry refused the plan: {} ({}).", refused.message, refused.name));
                let token = || {
                    crate::token_errors::token_refusal(logs).map(|refused| {
                        format!("The token program refused the plan: {} ({}).", refused.message, refused.name)
                    })
                };
                let message = registry.or_else(token).unwrap_or_else(|| error.to_string());

                Self { details: json!({ "logs": logs }), ..Self::refused("plan", message) }
            }
            PlanError::DoesNotFit { .. } | PlanError::MessageTooLong { .. } => {
                Self::refused(DOES_NOT_FIT, error.to_string())
            }
            PlanError::Refused { code, message } => Self {
                details: json!({ "refusal": { "code": code, "message": message } }),
                ..Self::refused("plan", error.to_string())
            },
            PlanError::Engine(_)
            | PlanError::Spec(_)
            | PlanError::NoBuilderResult
            | PlanError::BadClock
            | PlanError::NotTheFlowStep(_)
            | PlanError::NoScratch
            | PlanError::TooManyRounds
            | PlanError::RemoteRecipe
            | PlanError::RemoteOutput(_)
            | PlanError::RemoteNeedsAssertions
            | PlanError::ShieldedNote
            | PlanError::ShieldedSpend
            | PlanError::ShieldedCircuit
            | PlanError::ShieldedNotAlone
            | PlanError::FlowRecipe
            | PlanError::NoWitness
            | PlanError::WitnessDiffers
            | PlanError::WitnessRecipe
            | PlanError::NestedIntent
            | PlanError::StatedRecipe
            | PlanError::NotAVersion(_)
            | PlanError::WitnessCount { .. }
            | PlanError::RemoteTransaction(_)
            | PlanError::RemoteAnswerKind
            | PlanError::FrozenUnused
            | PlanError::ProviderSigner(_)
            | PlanError::OutOfOrder
            | PlanError::Unavailable(_)
            | PlanError::CheckFailed(_)
            | PlanError::ClustersDiffer
            | PlanError::NotAnOrganization(_)
            | PlanError::NotABook(_)
            | PlanError::NotTheSignersBook(_)
            | PlanError::BookRepeatsALabel(_)
            | PlanError::UnknownSigner(_)
            | PlanError::NoAccounts
            | PlanError::NoUnits
            | PlanError::BadTemplate
            | PlanError::UnsafeText
            | PlanError::Unresolved
            | PlanError::NotAMint(_)
            | PlanError::CannotProject(_)
            | PlanError::NoIntents
            | PlanError::NoInstructions
            | PlanError::NoRegistryAddress
            | PlanError::Guard(_)
            | PlanError::ReadInterface
            | PlanError::NotARead
            | PlanError::ReadBuilt
            | PlanError::ReadOutput(_)
            | PlanError::ReadTrailing
            | PlanError::NoFunder => Self::refused("plan", error.to_string()),
        }
    }
}

impl From<VerifyError> for ServiceError {
    fn from(error: VerifyError) -> Self {
        Self::refused("verify", error.to_string())
    }
}

impl From<ClientError> for ServiceError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Plan(error) => error.into(),
            ClientError::Verify(error) => error.into(),
            ClientError::Rpc(error) => Self::new(StatusCode::BAD_GATEWAY, "rpc", error.to_string()),
            ClientError::Decode(message) | ClientError::Compile(message) => Self::invalid_request(message),
            ClientError::Remote(message) => Self::new(StatusCode::BAD_GATEWAY, "remote", message),
            ClientError::MissingSigner(address) => {
                Self::refused("missingSigner", format!("no local wallet holds the key of {address}"))
            }
            ClientError::Relay(message) => Self::refused("relay", message),
            ClientError::Unproven(reason) => Self::refused("unproven", reason.to_string()),
        }
    }
}

impl From<MessageError> for ServiceError {
    fn from(error: MessageError) -> Self {
        ClientError::from(error).into()
    }
}

impl From<serde_json::Error> for ServiceError {
    fn from(error: serde_json::Error) -> Self {
        Self::invalid_request(format!("the body is not JSON: {error}"))
    }
}

impl IntoResponse for ServiceError {
    fn into_response(self) -> Response {
        let body = json!({ "error": { "code": self.code, "message": self.message, "details": self.details } });

        let mut response = (self.status, Json(body)).into_response();
        response.extensions_mut().insert(crate::http::ErrorCode(self.code));

        response
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_planner::{AccountMeta, Budget, Instruction, Transaction};
    use sdp_intents_spec::{AccountRole, Address};

    use super::*;

    fn transfer_simulation() -> Simulation {
        let payer = Address([1; 32]);
        let transfer = Instruction {
            program: Address::default(),
            accounts: vec![
                AccountMeta { address: payer, role: AccountRole::WritableSigner },
                AccountMeta { address: Address([2; 32]), role: AccountRole::Writable },
            ],
            data: [&2u32.to_le_bytes()[..], &1u64.to_le_bytes()].concat(),
        };
        let transaction = Transaction {
            fee_payer: payer,
            instructions: vec![transfer],
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        };

        Simulation { transaction, observe: Vec::new(), fixed: None, state: Vec::new() }
    }

    /// The message is the one that the simulation ran, so the Explorer's inspector can run it again.
    #[test]
    fn a_failed_simulation_gives_the_message_that_ran() {
        let simulation = transfer_simulation();
        let failed =
            PlanError::Simulation { error: "InstructionError(0, Custom(1))".to_owned(), logs: vec!["log".to_owned()] };

        let refusal = ServiceError::simulated(failed, &simulation);

        let ran = sdp_intents_client::rpc::simulation_transaction(&simulation).unwrap().message.serialize();
        let message = refusal.details.get("message").and_then(Value::as_str).unwrap();
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(message).unwrap(), ran);
        assert_eq!(refusal.details.get("logs"), Some(&json!(["log"])));
        assert_eq!(refusal.code, "plan");
    }

    #[test]
    fn a_builder_refusal_gives_its_code_and_message() {
        let refused = PlanError::Refused { code: "uncovered".to_owned(), message: "outside".to_owned() };

        let refusal = ServiceError::from(refused);

        assert_eq!(refusal.code, "plan");
        assert_eq!(refusal.message, "the builder refused: uncovered: outside");
        assert_eq!(refusal.details, json!({ "refusal": { "code": "uncovered", "message": "outside" } }));
    }

    #[test]
    fn a_plan_error_that_no_simulation_failed_gives_no_message() {
        let refusal = ServiceError::simulated(PlanError::NoBuilderResult, &transfer_simulation());

        assert_eq!(refusal.details, Value::Null);
    }
}
