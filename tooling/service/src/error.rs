//! Each refusal as JSON: `{ "error": { "code", "message", "details" } }`. The code is stable, and
//! the message is for people.

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::{json, Value};

use base64::Engine;
use intents_chain::ChainError;
use intents_client::json::base58;
use intents_client::{ClientError, MessageError};
use intents_compiler::diagnostic::Report;
use intents_compiler::Id;
use intents_planner::{PlanError, RunFirstAction, RunFirstInput, Simulation, SlotTime, VerifyError};

use crate::refusal_text::{is_out_of_scope, refusal_text, too_new_code};

/// The interfaces and the implementations that a plan's intents name, each once.
pub(crate) struct UsedDocuments {
    pub(crate) interfaces: Vec<Id>,
    pub(crate) implementations: Vec<Id>,
}

/// The stable code of a refusal. A client branches on the code and shows the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    AmbiguousImplementation,
    BadDocument,
    BuilderTooNew,
    Busy,
    CancelUnpaid,
    ConfirmedRead,
    DestinationCannotSpend,
    DoesNotApply,
    DoesNotFit,
    EnsureFailed,
    InvalidIntent,
    InvalidRequest,
    Kora,
    Labels,
    Landed,
    MintsNotInPool,
    MissingSigner,
    NeedsBuild,
    NeedsStoredExecute,
    NewAccount,
    NoDocument,
    NoImplementation,
    NoPayers,
    NoPrice,
    NoProver,
    NoRoute,
    NoVersion,
    NotAMint,
    NotAWhirlpool,
    NotApproved,
    OutOfScope,
    Paused,
    Plan,
    PreviewExpired,
    PrivateNotSupported,
    ProverBusy,
    ProverRefused,
    ProverUnavailable,
    Read,
    RegistryLoading,
    Relay,
    RelayUnavailable,
    Remote,
    Removed,
    RentCap,
    Rpc,
    RpcAccounting,
    RpcBudget,
    /// The builder refused until the person runs another action first, which `details.runFirst`
    /// names.
    RunFirst,
    SignatureMismatch,
    SignatureNeeded,
    /// The text would leave the bunker with no action that can move value out of its vault, and no
    /// way to change that.
    StrandsBunker,
    Timeout,
    Transaction,
    UnknownCircuit,
    UnknownImplementation,
    UnknownInterface,
    UnknownOrganization,
    Unproven,
    Unresolved,
    VectorWallet,
    Verify,
    VersionPin,
    VersionTooNew,
    WrongAccount,
    WrongDocument,
}

/// The code as JSON writes it, such as `invalidRequest`.
impl core::fmt::Display for ErrorCode {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match serde_json::to_value(self) {
            Ok(Value::String(name)) => formatter.write_str(&name),
            _ => Err(core::fmt::Error),
        }
    }
}

#[derive(Debug)]
pub struct ServiceError {
    pub status: StatusCode,
    pub code: ErrorCode,
    pub message: String,
    pub details: Value,
}

impl ServiceError {
    pub fn new(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into(), details: Value::Null }
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, message)
    }

    /// The request names something that the registry refuses, such as a removed version.
    pub fn refused(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, message)
    }

    pub fn not_found(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, code, message)
    }

    pub(crate) fn confirmed_read(signature: &str, error: impl core::fmt::Display) -> Self {
        Self {
            details: json!({ "signature": signature, "confirmed": true }),
            ..Self::new(
                StatusCode::BAD_GATEWAY,
                ErrorCode::ConfirmedRead,
                format!("The transaction confirmed, but its account refresh failed: {error}"),
            )
        }
    }

    /// A plan error after `simulation` ran. A failed simulation also gives the base64 message that
    /// ran, so a person can simulate it again, such as in the Explorer's inspector.
    pub(crate) fn simulated(error: PlanError, simulation: &Simulation) -> Self {
        let failed = matches!(error, PlanError::Simulation { .. });
        let unfunded = matches!(&error, PlanError::Simulation { error, .. } if is_fee_payer_error(error));
        let mut refusal = Self::from(error);
        if unfunded {
            refusal.message = format!(
                "{} pays the network fee and holds no SOL. Send SOL to it, then try again.",
                base58(&simulation.transaction.fee_payer)
            );
        }

        let message = intents_client::rpc::simulation_transaction(simulation)
            .map(|transaction| base64::engine::general_purpose::STANDARD.encode(transaction.message.serialize()));

        if let (true, Ok(message), Value::Object(details)) = (failed, message, &mut refusal.details) {
            details.insert("message".to_owned(), Value::String(message));
        }

        refusal
    }

    /// A refusal under a minimum age, with the wait in seconds for a version or in slots for a
    /// builder deploy.
    fn waiting(code: ErrorCode, wait: Value, error: &PlanError) -> Self {
        Self { details: json!({ "wait": wait }), ..Self::refused(code, error.to_string()) }
    }

    /// The refusal, with the wait of a builder deploy also at the cluster's measured slot time.
    /// Slot times change, so the seconds are an estimate.
    pub(crate) fn with_slot_time(mut self, slot_time: Option<SlotTime>) -> Self {
        let slots_left = self.details.pointer("/wait/slotsLeft").and_then(Value::as_u64);
        if let (Some(slots_left), Some(slot_time), Some(wait)) = (slots_left, slot_time, self.details.get_mut("wait")) {
            wait["estimatedSecondsLeft"] = slot_time.estimated_seconds(slots_left).into();
        }

        self
    }

    pub(crate) fn out_of_scope(logs: &[String]) -> Self {
        Self {
            details: json!({ "logs": logs }),
            ..Self::refused(ErrorCode::OutOfScope, "This bunker's scope does not allow this action.")
        }
    }

    /// Names the organizations that publish the plan's `implementations` when the scope refused it.
    /// A scope permits an implementation by the organization that publishes it, not by its
    /// interface's. Any other refusal stays the same.
    pub(crate) fn naming_scope_of(self, used: &UsedDocuments) -> Self {
        if self.code != ErrorCode::OutOfScope {
            return self;
        }

        let mut organizations: Vec<&str> = used.implementations.iter().map(|id| id.organization.as_str()).collect();
        organizations.sort_unstable();
        organizations.dedup();
        let message = match organizations.as_slice() {
            [] => self.message,
            [only] => format!("Your bunker does not allow actions from {only}. Allow it on the Scope page to use this."),
            [rest @ .., last] => format!(
                "Your bunker does not allow actions from one of {} and {last}. Allow them on the Scope page to use this.",
                rest.join(", ")
            ),
        };
        let details = json!({
            "logs": self.details.get("logs"),
            "organizations": organizations,
            "implementations": used.implementations.iter().map(Id::to_string).collect::<Vec<_>>(),
            "interfaces": used.interfaces.iter().map(Id::to_string).collect::<Vec<_>>(),
        });

        Self { message, details, ..self }
    }

    /// A registry document that does not read, such as one of a kind that the service does not know.
    pub fn bad_document(error: impl core::fmt::Display) -> Self {
        Self::refused(ErrorCode::BadDocument, error.to_string())
    }

    /// Each finding of the compiler, rendered against the request. The message holds them too,
    /// because a client shows the message alone.
    pub fn compile(report: &Report, text: &str) -> Self {
        let reasons = report.diagnostics.iter().map(|finding| finding.message.as_str()).collect::<Vec<_>>().join("; ");
        let findings: Vec<Value> = report
            .diagnostics
            .iter()
            .map(|finding| json!({ "pointer": finding.pointer, "message": finding.message, "help": finding.help_text() }))
            .collect();

        Self {
            details: json!({ "findings": findings, "rendered": report.render("request", text) }),
            ..Self::refused(ErrorCode::InvalidIntent, format!("the request does not compile: {reasons}"))
        }
    }
}

impl From<ChainError> for ServiceError {
    fn from(error: ChainError) -> Self {
        match &error {
            ChainError::Preflight { logs, .. } if is_out_of_scope(logs) => Self::out_of_scope(logs),
            ChainError::Preflight { logs, .. } => Self {
                details: json!({ "logs": logs }),
                ..Self::refused(
                    too_new_code(logs).unwrap_or(ErrorCode::Transaction),
                    refusal_text(logs).unwrap_or_else(|| error.to_string()),
                )
            },
            ChainError::BudgetExceeded { .. } => Self::refused(ErrorCode::RpcBudget, error.to_string()),
            ChainError::Rpc(_) | ChainError::Decode(_) => {
                Self::new(StatusCode::BAD_GATEWAY, ErrorCode::Rpc, error.to_string())
            }
        }
    }
}

/// The runtime refuses a fee payer that has no account or too few lamports before any instruction
/// runs. LiteSVM and the RPC both give the error's `Debug` form.
fn is_fee_payer_error(error: &str) -> bool {
    ["AccountNotFound", "InvalidAccountForFee", "InsufficientFundsForFee"].iter().any(|name| error.contains(name))
}

/// The logs are missing or cut, so the text names no program.
fn unnamed_failure(error: &str) -> String {
    format!("The simulation failed, and its logs do not show which program refused it: {error}.")
}

/// A failed simulation also gives the program logs, which name the instruction and the reason. A
/// builder's refusal also gives its own code, so a client can act on the code without the text.
impl From<PlanError> for ServiceError {
    fn from(error: PlanError) -> Self {
        match &error {
            PlanError::Simulation { logs, .. } if is_out_of_scope(logs) => Self::out_of_scope(logs),
            PlanError::Simulation { error, logs } => {
                let message = refusal_text(logs).unwrap_or_else(|| unnamed_failure(error));
                let code = too_new_code(logs).unwrap_or(ErrorCode::Plan);

                Self { details: json!({ "logs": logs }), ..Self::refused(code, message) }
            }
            PlanError::VersionTooNew { seconds_left, .. } => {
                Self::waiting(ErrorCode::VersionTooNew, json!({ "secondsLeft": seconds_left }), &error)
            }
            PlanError::BuilderTooNew { slots_left, .. } => {
                Self::waiting(ErrorCode::BuilderTooNew, json!({ "slotsLeft": slots_left }), &error)
            }
            PlanError::InterfaceVersion { .. } | PlanError::MinimumNotDeclared(_) => {
                Self::refused(ErrorCode::VersionTooNew, error.to_string())
            }
            PlanError::DoesNotFit { .. } | PlanError::ResultTooLarge { .. } => {
                Self::refused(ErrorCode::DoesNotFit, error.to_string())
            }
            PlanError::Refused { code, message } => Self {
                details: json!({ "refusal": { "code": code, "message": message } }),
                ..Self::refused(ErrorCode::Plan, error.to_string())
            },
            PlanError::RunFirst { code, message, action } => Self {
                details: json!({ "refusal": { "code": code, "message": message }, "runFirst": run_first_json(action) }),
                ..Self::refused(ErrorCode::RunFirst, error.to_string())
            },
            PlanError::Engine(_)
            | PlanError::Spec(_)
            | PlanError::DoesNotApply { .. }
            | PlanError::NoBuilderResult
            | PlanError::BadClock
            | PlanError::NoScratch
            | PlanError::TooManyRounds
            | PlanError::RemoteRecipe
            | PlanError::RemoteOutput(_)
            | PlanError::ShieldedNote
            | PlanError::ShieldedSpend
            | PlanError::ShieldedCircuit
            | PlanError::ShieldedNotAlone
            | PlanError::DirectNotAlone
            | PlanError::NoNestedCall
            | PlanError::NestedCallDiffers
            | PlanError::StatedRecipe
            | PlanError::NestedIntent
            | PlanError::StoredExecuteReenters(_)
            | PlanError::NotAVersion(_)
            | PlanError::RemoteTransaction(_)
            | PlanError::RemoteAnswerKind
            | PlanError::FrozenUnused
            | PlanError::ProviderSigner(_)
            | PlanError::OutOfOrder
            | PlanError::CheckFailed(_)
            | PlanError::ClustersDiffer
            | PlanError::NotABook(_)
            | PlanError::NotTheSignersBook(_)
            | PlanError::UnknownSigner(_)
            | PlanError::PayerSigner(_)
            | PlanError::NotNewAccount(_)
            | PlanError::NoAccounts
            | PlanError::NoUnits
            | PlanError::BadTemplate
            | PlanError::UnsafeText
            | PlanError::OwnLabelText
            | PlanError::ChainedInputOmitted
            | PlanError::ChainedSource(_)
            | PlanError::NoMeasuredIncrease(_)
            | PlanError::ChainNotExecuted
            | PlanError::ChainedBelowMinimum { .. }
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
            | PlanError::NoFunder
            | PlanError::BuilderDeployment(_) => Self::refused(ErrorCode::Plan, error.to_string()),
        }
    }
}

impl From<VerifyError> for ServiceError {
    fn from(error: VerifyError) -> Self {
        Self::refused(ErrorCode::Verify, error.to_string())
    }
}

impl From<ClientError> for ServiceError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Plan(error) => error.into(),
            ClientError::Verify(error) => error.into(),
            ClientError::Rpc(error) => Self::new(StatusCode::BAD_GATEWAY, ErrorCode::Rpc, error.to_string()),
            ClientError::Decode(message) | ClientError::Compile(message) => Self::invalid_request(message),
            ClientError::Remote(message) => Self::new(StatusCode::BAD_GATEWAY, ErrorCode::Remote, message),
            ClientError::MissingSigner(address) => {
                Self::refused(ErrorCode::MissingSigner, format!("no local wallet holds the key of {address}"))
            }
            ClientError::Relay(message) => Self::refused(ErrorCode::Relay, message),
            ClientError::Unproven(reason) => Self::refused(ErrorCode::Unproven, reason.to_string()),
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

impl From<JsonRejection> for ServiceError {
    fn from(rejection: JsonRejection) -> Self {
        Self::invalid_request(rejection.body_text())
    }
}

impl From<QueryRejection> for ServiceError {
    fn from(rejection: QueryRejection) -> Self {
        Self::invalid_request(rejection.body_text())
    }
}

impl From<PathRejection> for ServiceError {
    fn from(rejection: PathRejection) -> Self {
        Self::invalid_request(rejection.body_text())
    }
}

/// The body of every refusal: `{ "error": { "code", "message", "details" } }`.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Refusal<'e> {
    error: RefusalBody<'e>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct RefusalBody<'e> {
    code: ErrorCode,
    message: &'e str,
    #[cfg_attr(test, ts(type = "unknown"))]
    details: &'e Value,
}

impl<'e> From<&'e ServiceError> for Refusal<'e> {
    fn from(error: &'e ServiceError) -> Self {
        Self { error: RefusalBody { code: error.code, message: &error.message, details: &error.details } }
    }
}

impl IntoResponse for ServiceError {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(Refusal::from(&self))).into_response();
        response.extensions_mut().insert(self.code);

        response
    }
}

/// The action that a refusal names, as a wallet fills its command: an address input in base58, and a
/// number input in decimal.
fn run_first_json(action: &RunFirstAction) -> Value {
    let value = |input: &RunFirstInput| match input {
        RunFirstInput::Address(address) => Value::from(base58(address)),
        RunFirstInput::U64(number) => Value::from(number.to_string()),
    };
    let inputs: serde_json::Map<String, Value> =
        action.inputs.iter().map(|(name, input)| (name.clone(), value(input))).collect();

    json!({ "interface": action.interface, "inputs": inputs, "times": action.times })
}

#[cfg(test)]
mod tests {
    use intents_compiler::diagnostic::{Code, Diagnostic};
    use intents_planner::{AccountMeta, Budget, Instruction, Transaction};
    use intents_spec::{AccountRole, Address};

    use crate::failed_program::fixtures::registry_failure;

    use super::*;

    /// A client branches on these codes, so their JSON names stay fixed.
    #[test]
    fn the_codes_that_a_wallet_branches_on_keep_their_names() {
        let names =
            [ErrorCode::RelayUnavailable, ErrorCode::CancelUnpaid, ErrorCode::PreviewExpired, ErrorCode::RunFirst]
                .map(|code| code.to_string());

        assert_eq!(names, ["relayUnavailable", "cancelUnpaid", "previewExpired", "runFirst"]);
    }

    #[test]
    fn a_compile_refusal_states_each_finding() {
        let report = Report {
            diagnostics: vec![
                Diagnostic::new(Code::MissingKey, "/inputs", "missing the input `to`"),
                Diagnostic::new(Code::WrongType, "/inputs/amount", "expected a number"),
            ],
            syntax: None,
        };

        let refusal = ServiceError::compile(&report, "{}");

        assert_eq!(refusal.code, ErrorCode::InvalidIntent);
        assert_eq!(refusal.message, "the request does not compile: missing the input `to`; expected a number");
        assert_eq!(refusal.details.pointer("/findings/1/pointer"), Some(&json!("/inputs/amount")));
    }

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

        let ran = intents_client::rpc::simulation_transaction(&simulation).unwrap().message.serialize();
        let message = refusal.details.get("message").and_then(Value::as_str).unwrap();
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(message).unwrap(), ran);
        assert_eq!(refusal.details.get("logs"), Some(&json!(["log"])));
        assert_eq!(refusal.code, ErrorCode::Plan);
    }

    /// The message names the fee payer, and the details keep the logs and the message that ran.
    #[test]
    fn an_unfunded_fee_payer_names_the_payer() {
        let simulation = transfer_simulation();
        let failed = PlanError::Simulation { error: "InvalidAccountForFee".to_owned(), logs: Vec::new() };

        let refusal = ServiceError::simulated(failed, &simulation);

        let payer = base58(&simulation.transaction.fee_payer);
        assert_eq!(
            refusal.message,
            format!("{payer} pays the network fee and holds no SOL. Send SOL to it, then try again.")
        );
        assert!(refusal.details.get("message").is_some_and(Value::is_string));
    }

    #[test]
    fn a_failure_without_logs_names_no_program() {
        let failed = PlanError::Simulation { error: "InstructionError(3, Custom(6000))".to_owned(), logs: Vec::new() };

        assert_eq!(
            ServiceError::from(failed).message,
            "The simulation failed, and its logs do not show which program refused it: InstructionError(3, Custom(6000))."
        );
    }

    #[test]
    fn a_preflight_failure_names_the_program_and_keeps_an_unknown_blockhash() {
        let logs = registry_failure(6040);
        let refused =
            ServiceError::from(ChainError::Preflight { reason: "Transaction simulation failed".to_owned(), logs });
        let unknown = ChainError::Preflight { reason: "Blockhash not found".to_owned(), logs: Vec::new() };

        assert_eq!(
            refused.message,
            "The registry refused the plan: The list holds this label for another address (LabelTaken)."
        );
        assert_eq!(ServiceError::from(unknown).message, "the RPC refused the transaction: Blockhash not found");
    }

    #[test]
    fn an_out_of_scope_plan_has_its_own_code_and_names_the_action() {
        let refused = || {
            ServiceError::from(PlanError::Simulation {
                error: "InstructionError(2, Custom(6056))".to_owned(),
                logs: registry_failure(6056),
            })
        };
        let id = |text: &str| Id::parse(text).unwrap();
        let used = |pairs: &[(&str, &str)]| UsedDocuments {
            interfaces: pairs.iter().map(|(interface, _)| id(interface)).collect(),
            implementations: pairs.iter().map(|(_, implementation)| id(implementation)).collect(),
        };
        let swap = refused().naming_scope_of(&used(&[("solana.org/token.swap", "chewing.glass/orca.whirlpools.swap")]));
        let both = refused().naming_scope_of(&used(&[
            ("solana.org/token.swap", "chewing.glass/orca.whirlpools.swap"),
            ("ore.com/miner.claim", "ore.com/ore.miner.claim.sol"),
        ]));

        assert_eq!(swap.code, ErrorCode::OutOfScope);
        assert_eq!(
            swap.message,
            "Your bunker does not allow actions from chewing.glass. Allow it on the Scope page to use this."
        );
        assert_eq!(
            swap.details,
            json!({
                "logs": registry_failure(6056),
                "organizations": ["chewing.glass"],
                "implementations": ["chewing.glass/orca.whirlpools.swap"],
                "interfaces": ["solana.org/token.swap"],
            })
        );
        assert_eq!(
            both.message,
            "Your bunker does not allow actions from one of chewing.glass and ore.com. Allow them on the Scope page to use this."
        );
    }

    #[test]
    fn a_refusal_that_is_not_of_the_scope_names_no_action() {
        let used = UsedDocuments { interfaces: vec![Id::parse("a.com/b").unwrap()], implementations: vec![] };
        let refusal = ServiceError::refused(ErrorCode::Plan, "other").naming_scope_of(&used);

        assert_eq!((refusal.code, refusal.message.as_str()), (ErrorCode::Plan, "other"));
    }

    #[test]
    fn a_lamport_shortfall_names_both_amounts() {
        let logs = vec!["Transfer: insufficient lamports 0, need 4069080".to_owned()];
        let failed = PlanError::Simulation { error: "InstructionError(1, Custom(1))".to_owned(), logs };

        let refusal = ServiceError::from(failed);

        assert_eq!(
            refusal.message,
            "The System program refused a transfer: the paying account holds 0 SOL and needs 0.00406908 SOL."
        );
    }

    #[test]
    fn a_builder_refusal_gives_its_code_and_message() {
        let refused = PlanError::Refused { code: "uncovered".to_owned(), message: "outside".to_owned() };

        let refusal = ServiceError::from(refused);

        assert_eq!(refusal.code, ErrorCode::Plan);
        assert_eq!(refusal.message, "the builder refused: uncovered: outside");
        assert_eq!(refusal.details, json!({ "refusal": { "code": "uncovered", "message": "outside" } }));
    }

    /// A refusal that names an action to run first gives the action as a wallet fills its command.
    #[test]
    fn a_refusal_that_names_an_action_carries_it() {
        let action = RunFirstAction {
            interface: "solana.org/stake.liquid.update@^1".to_owned(),
            inputs: vec![("pool".to_owned(), RunFirstInput::Address(Address([7; 32])))],
            times: 2,
        };
        let message = "This stake pool needs its update for this epoch first.".to_owned();
        let refused = PlanError::RunFirst { code: "poolUpdateDue".to_owned(), message, action: Box::new(action) };

        let refusal = ServiceError::from(refused);

        let pool = base58(&Address([7; 32]));
        assert_eq!(refusal.code, ErrorCode::RunFirst);
        assert_eq!(
            refusal.message,
            format!(
                "This stake pool needs its update for this epoch first. Run solana.org/stake.liquid.update@^1 with pool {pool} 2 times first."
            )
        );
        assert_eq!(
            refusal.details["runFirst"],
            json!({ "interface": "solana.org/stake.liquid.update@^1", "inputs": { "pool": pool }, "times": 2 })
        );
        assert_eq!(refusal.details["refusal"]["code"], "poolUpdateDue");
    }

    #[test]
    fn a_built_result_past_the_return_data_is_refused_in_a_sentence() {
        let refusal = ServiceError::from(PlanError::ResultTooLarge { len: 1_247 });

        assert_eq!(refusal.code, ErrorCode::DoesNotFit);
        assert_eq!(
            refusal.message,
            "this change is too large for one step: its built result is 1247 bytes, and a step returns at most 1024 bytes. Split it into smaller changes"
        );
    }

    #[test]
    fn a_plan_error_that_no_simulation_failed_gives_no_message() {
        let refusal = ServiceError::simulated(PlanError::NoBuilderResult, &transfer_simulation());

        assert_eq!(refusal.details, Value::Null);
    }
}
