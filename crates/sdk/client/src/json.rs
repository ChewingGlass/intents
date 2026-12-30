//! The JSON forms of a plan and of a verified transaction, which the CLI prints and the service
//! returns.

use base64::Engine as _;
use serde_json::{json, Value};

use intents_planner::wire::{
    ComputeBudgetJson, Decimal, IntentJson, PlanJson, PlanKind, PlanSpec, SignerJson, SimulationJson, TransactionJson,
};
use intents_planner::{Instruction, PlannedIntent, VerifiedTransaction};
use intents_spec::Address;

use intents_planner::json::verified_json;
pub use intents_planner::json::{base58, from_base58, from_hex, hex, spend_json as spend};

use crate::Prepared;

/// A plan in the shape of `DESIGN.md`, section 4.1. `request` is the plan request as JSON.
/// `transaction` is there when the request asks for it. A provider's transaction has no
/// `instructions` and no `computeBudget`, because the provider signed every byte of its message.
pub fn plan(prepared: &Prepared, request: Value) -> Value {
    json!(plan_json(prepared, request))
}

pub fn plan_json(prepared: &Prepared, request: Value) -> PlanJson {
    let plan = &prepared.plan;
    let budget = plan.transaction.budget;
    let built = plan.frozen.is_none();
    let transaction = prepared.compiled.as_ref().map(|compiled| TransactionJson {
        version: compiled.message.version().json(),
        message_bytes: compiled.message.bytes().to_vec(),
        last_valid_block_height: compiled.last_valid_block_height.map(Decimal),
        presigned: plan.frozen.iter().flat_map(|frozen| frozen.signatures.iter().cloned()).collect(),
    });

    PlanJson {
        spec: PlanSpec::Intents1,
        kind: PlanKind::Plan,
        request,
        message: plan.message.clone(),
        intents: plan.intents.iter().map(IntentJson::of).collect(),
        signers: plan.signatures.iter().map(SignerJson::of).collect(),
        priority_fee_lamports: plan.transaction.priority_fee_lamports,
        instructions: built.then(|| plan.transaction.instructions.clone()),
        compute_budget: built.then_some(ComputeBudgetJson {
            unit_limit: budget.compute_unit_limit,
            loaded_accounts_data_size_limit: budget.loaded_accounts_data_size_limit,
            heap_size: budget.heap_size,
            larger_heap: budget.requests_larger_heap(),
        }),
        transaction,
        simulation: SimulationJson {
            units_consumed: plan.units_consumed,
            units_by_instruction: plan.units_by_instruction.iter().map(|units| units.map(Decimal)).collect(),
        },
    }
}

/// `verify` and `span` are positions in the transaction's instructions.
pub fn intent_json(intent: &PlannedIntent) -> Value {
    json!(IntentJson::of(intent))
}

/// The `EarnVaultInstruction` shape: base58 addresses, numeric roles, and base64 data.
pub fn instruction(instruction: &Instruction) -> Value {
    json!(instruction)
}

/// The whole intents that a caller knows, from a list of base64 intents or of a plan's intents,
/// each with its `intent`. A private intent's message renders from one of them.
pub fn known_intents(list: Option<&Value>) -> Result<Vec<Vec<u8>>, String> {
    let Some(list) = list else { return Ok(Vec::new()) };
    let entries = list.as_array().ok_or("`intents` is not a list")?;

    entries
        .iter()
        .map(|entry| {
            let text = entry.as_str().or_else(|| entry.get("intent").and_then(Value::as_str));
            let text = text.ok_or("each of `intents` is a base64 intent, or a plan's intent with `intent`")?;

            base64::engine::general_purpose::STANDARD
                .decode(text)
                .map_err(|error| format!("an intent is not base64: {error}"))
        })
        .collect()
}

/// Every whole intent of a plan's JSON `intents`.
pub fn plan_known_intents(plan: &Value) -> Result<Vec<Vec<u8>>, String> {
    known_intents(plan.get("intents"))
}

/// The signer's book of labels that a body or a plan request names as `labels`, in base58.
pub fn book(labels: Option<&Value>) -> Result<Option<Address>, String> {
    let Some(labels) = labels.filter(|labels| !labels.is_null()) else { return Ok(None) };
    let text = labels.as_str().ok_or("`labels` is the base58 address of a book")?;

    from_base58(text).map(Some).ok_or_else(|| "`labels` is not a base58 address".to_owned())
}

pub fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// What a transaction proves to its signer. `matches` compares the message with `expected`, the
/// message of the plan, when the caller has one.
pub fn verified(verified: &VerifiedTransaction, expected: Option<&str>) -> Value {
    let mut fields = verified_json(verified);
    fields.shift_insert(1, "matches".to_owned(), json!(expected.map(|expected| expected == verified.message)));

    Value::Object(fields)
}
