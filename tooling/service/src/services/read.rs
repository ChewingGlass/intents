//! `POST /v1/read`: the outputs of a read interface (`DESIGN.md`, 4.20). A read lands nothing, so
//! its outputs prove nothing onchain. A write that uses them bounds its amounts with its own
//! postconditions. An `intent` output returns as the stated intent's JSON (`stated_intents.rs`).
//! `storedIntents` holds the intent of each stored `execute` that a `bytes[]` output holds.

use crate::registry::WalletAge;
use crate::ErrorCode;
use serde_json::{json, Map, Value};

use intents_chain::{CachedRpc, Freshness};
use intents_client::fresh_address;
use intents_client::remote::{self, RemoteTransport};
use intents_compiler::{decompile_expression, IdRange};
use intents_engine::{output_len, EngineError};
use intents_planner::json::from_hex;
use intents_planner::{
    outputs_with_amounts_json, AccountMap, Funder, PlanError, ReadRequest, ReadResult, ReadStep, Reader, RemoteCall,
};
use intents_spec::invocation::nested_call::StoredExecute;
use intents_spec::{BaseType, Implementation, Interface, Versioned};

use crate::describe::recipe_name;
use crate::error::ServiceError;
use crate::registry::{catalog, Document, IntentReference, Registry};
use crate::requests::wire::WireAddress;
use crate::Service;

/// A borsh `Vec<u8>` starts with its `u32` length.
const LENGTH_PREFIX: usize = 4;

/// A read takes at most 4 `read` address levels and 4 builder rounds, and one fetch of the mints that its
/// templates name.
const MAX_READ_ROUNDS: usize = 10;

/// A body of `{ "interface", "implementation", "inputs", "allowUnapproved", "funder" }`. `funder`
/// names an account that pays a builder simulation, which a service that simulates over RPC needs.
pub async fn read(service: &Service, body: &crate::requests::planning::ReadRequest) -> Result<Value, ServiceError> {
    read_with(service, body, body.allow_unapproved).await
}

/// [`read`] with an approved implementation alone, whatever the body states. A plan takes a stored
/// `execute` or a stated input only from such a read, so an unapproved implementation never names
/// what a signer approves.
pub(crate) async fn approved(
    service: &Service,
    body: &crate::requests::planning::ReadRequest,
) -> Result<Value, ServiceError> {
    read_with(service, body, false).await
}

async fn read_with(
    service: &Service,
    body: &crate::requests::planning::ReadRequest,
    allow_unapproved: bool,
) -> Result<Value, ServiceError> {
    let reference = reference(body, allow_unapproved)?;
    let documents = Registry { chain: &service.chain }
        .intent_documents(core::slice::from_ref(&reference), WalletAge::NONE)
        .await?
        .pop()
        .ok_or_else(|| ServiceError::not_found(ErrorCode::UnknownInterface, "the registry holds no such read"))?;
    let catalog = catalog([&documents.interface, &documents.implementation])?;
    let intent = json!({
        "spec": "intents@1",
        "kind": "intent",
        "interface": &body.interface,
        "implementation": &body.implementation,
        "inputs": &body.inputs,
    });
    let text = crate::amounts::in_base_units(&service.chain, &catalog, &intent, None).await?.to_string();
    let compiled = catalog.compile_intent(&text).map_err(|report| ServiceError::compile(&report, &text))?;

    let funder = funder(&service.chain, body.funder);
    let request = ReadRequest {
        interface: &documents.interface.bytes,
        implementation: &documents.implementation.bytes,
        intent: &compiled.bytes,
        funder,
    };
    let result = run(service, request, &body.implementation).await?;

    answer(service, &documents.interface, &documents.implementation, &result).await
}

/// The answer of one read: its documents' ids, the outputs as JSON, and the rendered texts.
pub(crate) async fn answer(
    service: &Service,
    interface_document: &Document,
    implementation_document: &Document,
    result: &ReadResult,
) -> Result<Value, ServiceError> {
    let interface = Interface::parse(&interface_document.bytes).map_err(PlanError::from)?;
    let implementation = Implementation::parse(&implementation_document.bytes).map_err(PlanError::from)?;
    let mut outputs = outputs_with_amounts_json(&interface, &result.outputs, &result.amounts)?;

    let values = output_values(&interface, &result.outputs)?;

    for stated in stated_outputs(&interface, &values)? {
        let intent = Versioned::parse(stated.intent).map_err(PlanError::from)?;
        let json = crate::stated_intents::stated_intent_json(&service.chain, intent).await?;
        outputs.insert(stated.name, json);
    }

    let stored_intents = stored_intents(service, &interface, &outputs).await?;
    let interface_name = interface.name().map_err(PlanError::from)?;
    let implementation_name = implementation.name().map_err(PlanError::from)?;
    let id = |organization: &str, name: &[u8], version| {
        format!("{organization}/{}@{}", String::from_utf8_lossy(name), version)
    };

    Ok(json!({
        "interface": id(&interface_document.organization, interface_name, interface.id().version),
        "implementation": id(&implementation_document.organization, implementation_name, implementation.id().version),
        "recipe": recipe_name(implementation.recipe().map_err(PlanError::from)?),
        "outputs": Value::Object(outputs),
        "storedIntents": Value::Object(stored_intents),
        "rawOutputs": intents_planner::json::hex(&result.outputs),
        "message": result.message,
        "display": result.display,
    }))
}

/// An `intent` output by name, with the stated intent's document.
struct StatedOutput<'o> {
    name: String,
    intent: &'o [u8],
}

/// The value of each output in the borsh outputs, which the reader checked, in order.
fn output_values<'o>(interface: &Interface<'_>, outputs: &'o [u8]) -> Result<Vec<&'o [u8]>, PlanError> {
    let mut rest = outputs;

    (0u8..)
        .zip(interface.outputs()?)
        .map(|(index, output)| {
            let len = output_len(output, rest).ok_or(PlanError::ReadOutput(index))?;
            let (value, after) = rest.split_at_checked(len).ok_or(PlanError::ReadOutput(index))?;
            rest = after;

            Ok(value)
        })
        .collect()
}

fn stated_outputs<'o>(interface: &Interface<'_>, values: &[&'o [u8]]) -> Result<Vec<StatedOutput<'o>>, PlanError> {
    let outputs = interface.outputs()?;
    let mut stated = Vec::new();

    for ((output, value), index) in outputs.iter().zip(values).zip(0u8..) {
        if output.value_type()?.base == BaseType::StatedIntent {
            let name = String::from_utf8_lossy(interface.text(output.name)?).into_owned();
            let intent = value.get(LENGTH_PREFIX..).ok_or(PlanError::ReadOutput(index))?;
            stated.push(StatedOutput { name, intent });
        }
    }

    Ok(stated)
}

/// The intents of each `bytes[]` output, in the order of its values. A value that is not one stored
/// `execute` gives `null`, so a client can show that it does not know what the value does.
async fn stored_intents(
    service: &Service,
    interface: &Interface<'_>,
    outputs: &Map<String, Value>,
) -> Result<Map<String, Value>, ServiceError> {
    let mut stored = Map::new();

    for name in byte_lists(interface)? {
        let mut intents = Vec::new();

        for data in outputs.get(&name).and_then(Value::as_array).into_iter().flatten() {
            intents.push(match stored_intent(data) {
                Some(stated) => {
                    let stated = Versioned::parse(&stated).map_err(PlanError::from)?;

                    crate::stated_intents::stated_intent_json(&service.chain, stated).await?
                }
                None => Value::Null,
            });
        }

        stored.insert(name, Value::Array(intents));
    }

    Ok(stored)
}

/// The names of the `bytes[]` outputs.
fn byte_lists(interface: &Interface<'_>) -> Result<Vec<String>, PlanError> {
    let mut names = Vec::new();

    for output in interface.outputs()? {
        let value_type = output.value_type()?;

        if value_type.base == BaseType::Bytes && value_type.array {
            names.push(String::from_utf8_lossy(interface.text(output.name)?).into_owned());
        }
    }

    Ok(names)
}

/// The intent of the stored `execute` in the hex in `data`, a [`Versioned`] instruction data, with
/// its version accounts.
fn stored_intent(data: &Value) -> Option<Vec<u8>> {
    let data = from_hex(data.as_str()?)?;
    let call = Versioned::parse(&data).ok()?;
    let stored = StoredExecute::parse(call.bytes).ok()?;

    Some(Versioned { versions: call.versions, bytes: stored.step().intent }.to_vec())
}

fn reference(
    body: &crate::requests::planning::ReadRequest,
    allow_unapproved: bool,
) -> Result<IntentReference, ServiceError> {
    Ok(IntentReference {
        interface: IdRange::parse(&body.interface).map_err(ServiceError::invalid_request)?,
        implementation: IdRange::parse(&body.implementation).map_err(ServiceError::invalid_request)?,
        allow_unapproved,
    })
}

/// The service's simulator gives a fresh address the lamports. A simulation over RPC needs a funded
/// account that the caller names, and without one a program read fails.
pub(crate) fn funder(chain: &CachedRpc, named: Option<WireAddress>) -> Option<Funder> {
    match (named, chain.simulates_in_process()) {
        (Some(WireAddress(address)), _) => Some(Funder::Account(address)),
        (None, true) => Some(Funder::Simulated(fresh_address())),
        (None, false) => None,
    }
}

/// `name` names the implementation in an error.
async fn run(service: &Service, request: ReadRequest<'_>, name: &str) -> Result<ReadResult, ServiceError> {
    let chain = &service.chain;
    let interface = request.interface;
    let implementation = request.implementation;
    let mut reader = Reader::new(request, fresh_address())?;
    let mut accounts = AccountMap::default();

    for _ in 0..MAX_READ_ROUNDS {
        let step = reader.next(&accounts).map_err(|error| read_failure(error, interface, implementation, name))?;

        match step {
            ReadStep::Fetch(addresses) => {
                let fetched = chain.accounts(&addresses, Freshness::Live).await?;
                accounts.insert_fetched(&addresses, fetched);
            }
            ReadStep::Simulate(simulation) => reader.simulated(chain.simulate(&simulation, &accounts).await?)?,
            ReadStep::Call(call) => reader.called(&call_endpoint(&service.remote, &call).await?)?,
            ReadStep::Done(result) => return Ok(*result),
        }
    }

    Err(ServiceError::refused(ErrorCode::Read, format!("the read needs more than {MAX_READ_ROUNDS} rounds")))
}

/// A failed `ensure` names the implementation and the inputs that its condition reads, for a
/// person. The details hold the condition as the JSON that states it. Any other error stays as it
/// is.
pub(crate) fn read_failure(error: PlanError, interface: &[u8], implementation: &[u8], name: &str) -> ServiceError {
    let PlanError::Engine(EngineError::EnsureFailed { condition }) = error else {
        return error.into();
    };
    let stated = decompile_expression(implementation, interface, condition).ok();
    let inputs = stated.as_ref().map(condition_inputs).unwrap_or_default();
    let message = crate::describe::refused_inputs_text(crate::describe::short_name(name), &inputs);

    ServiceError {
        details: json!({ "implementation": name, "condition": stated }),
        ..ServiceError::refused(ErrorCode::EnsureFailed, message)
    }
}

/// The inputs that a stated condition names, such as `asset` for `{inputs.asset}`, once each.
fn condition_inputs(condition: &Value) -> Vec<String> {
    let named = match condition {
        Value::String(text) => text
            .strip_prefix("{inputs.")
            .and_then(|rest| rest.strip_suffix('}'))
            .map(str::to_owned)
            .into_iter()
            .collect(),
        Value::Array(values) => values.iter().flat_map(condition_inputs).collect(),
        Value::Object(map) => map.values().flat_map(condition_inputs).collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) => Vec::new(),
    };

    named.into_iter().fold(Vec::new(), |mut found: Vec<String>, input| {
        if !found.contains(&input) {
            found.push(input);
        }
        found
    })
}

/// Calls a remote read's endpoint through the service's one transport. The reader checks that each
/// output is a value of its type.
pub(crate) async fn call_endpoint(
    transport: &RemoteTransport,
    call: &RemoteCall,
) -> Result<Map<String, Value>, ServiceError> {
    let reply = transport.post_json(&call.url, &remote::read_request_body(call)).await?;

    Ok(remote::read_outputs(reply.status, &reply.answer)?)
}

#[cfg(test)]
mod tests {
    use intents_compiler::Catalog;
    use intents_planner::json::hex;
    use intents_spec::invocation::execute_args::{AccountCount, ExecuteArgsView, StepView};
    use intents_spec::{Address, IntentVersions};

    use super::*;

    const INTERFACES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/solana.org/compiled/interfaces");

    fn step(intent: &[u8]) -> StepView<'_> {
        StepView {
            intent,
            outputs: &[],
            builder_stated: &[],
            rent_cap: 0,
            accounts: &[],
            chain_len: AccountCount::default(),
            supplied: &[],
            nested_calls: &[],
            builder_program_data: AccountCount::default(),
            chained: None,
        }
    }

    fn execute(steps: Vec<StepView<'_>>) -> Value {
        let args = ExecuteArgsView {
            steps,
            expires_at: u64::MAX,
            issued_at: 0,
            principal: None,
            relay_fee: None,
            guards: Vec::new(),
            labels: None,
        };

        let call = Versioned { versions: VERSIONS, bytes: &args.instruction_data().unwrap() }.to_vec();

        Value::from(hex(&call))
    }

    const VERSIONS: IntentVersions = IntentVersions { interface: Address([1; 32]), implementation: Address([2; 32]) };

    #[test]
    fn only_one_stored_execute_gives_an_intent() {
        let stated = Versioned { versions: VERSIONS, bytes: b"transfer" }.to_vec();
        assert_eq!(stored_intent(&execute(vec![step(b"transfer")])), Some(stated));

        assert_eq!(stored_intent(&execute(vec![step(b"transfer"), step(b"burn")])), None);
        assert_eq!(stored_intent(&Value::from("")), None);
        assert_eq!(stored_intent(&Value::from("0102")), None);
        assert_eq!(stored_intent(&Value::Null), None);
    }

    #[test]
    fn the_batch_part_read_lists_stored_executes() {
        let read = |path: &str| std::fs::read_to_string(format!("{INTERFACES}/{path}.json")).unwrap();
        let mut catalog = Catalog::default()
            .with_publisher("solana.org", Address([7; 32]))
            .with_publisher("chewing.glass", Address([9; 32]));
        let mut lists = |path: &str| {
            let bytes = catalog.compile_interface(&read(path)).unwrap().bytes.clone();
            byte_lists(&Interface::parse(&bytes).unwrap()).unwrap()
        };

        assert_eq!(lists("multisig/batch/part"), ["executes"]);
        assert_eq!(lists("multisig/batch"), Vec::<String>::new());
    }
}
