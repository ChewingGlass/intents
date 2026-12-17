//! `POST /v1/read`: the outputs of a read interface (`DESIGN.md`, 4.20). A read lands nothing, so
//! its outputs prove nothing onchain. A write that uses them bounds its amounts with its own
//! postconditions. An `intent` output returns as the stated intent's JSON (`stated_intents.rs`), with
//! whether it builds what the read says it builds (`intent_checks.rs`).

use serde_json::{json, Map, Value};

use intents_chain::{CachedRpc, Freshness};
use intents_client::fresh_address;
use intents_client::json::from_base58;
use intents_client::remote::{self, RemoteTransport};
use intents_compiler::{decompile_expression, IdRange};
use intents_engine::{output_len, EngineError};
use intents_planner::{
    outputs_with_amounts_json, AccountMap, Funder, PlanError, ReadRequest, ReadResult, ReadStep, Reader, RemoteCall,
};
use intents_spec::{Address, BaseType, Implementation, Interface};

use crate::describe::recipe_name;
use crate::error::ServiceError;
use crate::intent_checks::Claim;
use crate::registry::{catalog, Document, IntentReference, Registry};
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

/// [`read`] with an approved implementation alone, whatever the body states. A plan takes an output intent
/// or a stated input only from such a read, so an unapproved implementation never names what a
/// signer approves.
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
        .intent_documents(core::slice::from_ref(&reference))
        .await?
        .pop()
        .ok_or_else(|| ServiceError::not_found("unknownInterface", "the registry holds no such read"))?;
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

    let funder = funder(&service.chain, body.funder.as_deref())?;
    let request = ReadRequest {
        interface: &documents.interface.bytes,
        implementation: &documents.implementation.bytes,
        intent: &compiled.bytes,
        funder,
    };
    let result = run(service, request, &body.implementation).await?;

    answer(service, &documents.interface, &documents.implementation, &result, funder).await
}

/// The answer of one read: its documents' ids, the outputs as JSON, and the rendered texts. Each
/// `intent` output carries whether it builds what the read says it builds.
pub(crate) async fn answer(
    service: &Service,
    interface_document: &Document,
    implementation_document: &Document,
    result: &ReadResult,
    funder: Option<Funder>,
) -> Result<Value, ServiceError> {
    let interface = Interface::parse(&interface_document.bytes).map_err(PlanError::from)?;
    let implementation = Implementation::parse(&implementation_document.bytes).map_err(PlanError::from)?;
    let mut outputs = outputs_with_amounts_json(&interface, &result.outputs, &result.amounts)?;

    let values = output_values(&interface, &result.outputs)?;

    for stated in stated_outputs(&interface, &values)? {
        let mut json = crate::stated_intents::stated_intent_json(&service.chain, stated.intent).await?;

        if let Some(claim) = stated.claim {
            crate::intent_checks::add_match(service, &mut json, &claim, funder).await?;
        }

        outputs.insert(stated.name, json);
    }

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
        "rawOutputs": intents_planner::json::hex(&result.outputs),
        "message": result.message,
        "display": result.display,
    }))
}

/// An `intent` output by name, with the stated intent's document, and what the read says it builds.
struct StatedOutput<'o> {
    name: String,
    intent: &'o [u8],
    claim: Option<Claim>,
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

/// Each `intent` output, with the claim of the hash and the rent payer that its check names.
fn stated_outputs<'o>(interface: &Interface<'_>, values: &[&'o [u8]]) -> Result<Vec<StatedOutput<'o>>, PlanError> {
    let value = |index: u8| values.get(usize::from(index)).copied().ok_or(PlanError::ReadOutput(index));
    let mut stated = Vec::new();

    for (output, index) in interface.outputs()?.iter().zip(0u8..) {
        if output.value_type()?.base != BaseType::StatedIntent {
            continue;
        }

        let claim = match interface.intent_check(intents_spec::Index::new(index))? {
            Some(check) => {
                let hash =
                    value(check.builds.into())?.get(LENGTH_PREFIX..).and_then(|bytes| <[u8; 32]>::try_from(bytes).ok());
                let rent_payer = <[u8; 32]>::try_from(value(check.rent_payer.into())?).ok();
                let (Some(instructions_hash), Some(rent_payer)) = (hash, rent_payer) else {
                    return Err(PlanError::ReadOutput(check.builds.into()));
                };

                Some(Claim { instructions_hash, rent_payer: Address(rent_payer) })
            }
            None => None,
        };
        let name = String::from_utf8_lossy(interface.text(output.name)?).into_owned();
        let intent = value(index)?.get(LENGTH_PREFIX..).ok_or(PlanError::ReadOutput(index))?;
        stated.push(StatedOutput { name, intent, claim });
    }

    Ok(stated)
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
pub(crate) fn funder(chain: &CachedRpc, named: Option<&str>) -> Result<Option<Funder>, ServiceError> {
    match (named, chain.simulates_in_process()) {
        (Some(text), _) => {
            let address =
                from_base58(text).ok_or_else(|| ServiceError::invalid_request("`funder` is a base58 address"))?;

            Ok(Some(Funder::Account(address)))
        }
        (None, true) => Ok(Some(Funder::Simulated(fresh_address()))),
        (None, false) => Ok(None),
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

    Err(ServiceError::refused("read", format!("the read needs more than {MAX_READ_ROUNDS} rounds")))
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
        ..ServiceError::refused("ensureFailed", message)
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
