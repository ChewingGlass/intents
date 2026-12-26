//! The stored `execute`s that an intent output names, when a request leaves them out (`DESIGN.md`,
//! 4.21). An interface names the read whose `bytes` output holds the stored `execute`, or whose
//! `bytes[]` output holds one for each stored message. Each is the instruction data with the
//! addresses of its step's two version accounts first (`intents_spec::Versioned`). The service runs that
//! read with the implementation's read binding, so a vote needs only its transaction from its caller.
//!
//! A read proves nothing. The planner compares the hash of the stored `execute` with the output, and
//! `execute` does so again onchain, so a wrong read makes the plan fail. The service runs the read
//! only with an approved implementation (`read::approved`).
//!
//! RPC: the intent's documents, which planning reads anyway, at most one read of organizations
//! that the documents do not name, then the read's own calls (`read.rs`).

use crate::registry::WalletAge;
use crate::ErrorCode;
use serde_json::{json, Map, Value};

use intents_chain::Freshness;
use intents_compiler::{decompile_implementation, decompile_interface, IdRange, Organizations};
use intents_planner::json::from_hex;
use intents_spec::invocation::nested_call::StoredExecute;
use intents_spec::{Address, Implementation, Interface, Versioned};

use crate::error::ServiceError;
use crate::registry::{IntentDocuments, IntentReference, Registry};
use crate::requests::planning::ReadRequest;
use crate::Service;

/// The field of a request's intent that holds the hex data of each stored `execute`.
const STORED_EXECUTES: &str = "storedExecutes";

/// A stored `execute` as a [`Versioned`] instruction data in hex, and the intent of its step as JSON.
pub(crate) struct FoundExecute {
    data: String,
    intent: Value,
}

impl FoundExecute {
    pub(crate) fn json(self) -> Value {
        json!({ "data": self.data, "intent": self.intent })
    }
}

/// Puts the stored `execute`s in each intent of `request` that needs one and holds none. Answers what
/// it put in each intent, in the order of the intents.
pub(crate) async fn add_stored_executes(
    service: &Service,
    request: &mut Value,
) -> Result<Vec<Vec<FoundExecute>>, ServiceError> {
    let intents = request.get_mut("intents").and_then(Value::as_array_mut).map(Vec::as_mut_slice).unwrap_or_default();
    let mut found = Vec::with_capacity(intents.len());

    for intent in intents.iter_mut() {
        let executes = match intent.get(STORED_EXECUTES).is_some() {
            true => Vec::new(),
            false => stored_executes(service, intent).await?,
        };

        if let Some(fields) = intent.as_object_mut().filter(|_| !executes.is_empty()) {
            fields.insert(STORED_EXECUTES.to_owned(), executes.iter().map(|execute| execute.data.as_str()).collect());
        }

        found.push(executes);
    }

    Ok(found)
}

/// Takes each intent's stored `execute`s out of the request, which the plan's compiler does not read,
/// in the order of the intents.
pub(crate) fn take_stored_executes(request: &mut Value) -> Result<Vec<Vec<Vec<u8>>>, ServiceError> {
    let intents = request.get_mut("intents").and_then(Value::as_array_mut).into_iter().flatten();
    let stated = intents.map(|intent| intent.as_object_mut().and_then(|intent| intent.remove(STORED_EXECUTES)));
    let invalid = || {
        ServiceError::invalid_request(
            "`storedExecutes` is a list of the hex of stored `execute`s, each with its version accounts first",
        )
    };

    stated
        .map(|stated| match stated {
            None => Ok(Vec::new()),
            Some(Value::Array(data)) => {
                data.iter().map(|data| data.as_str().and_then(from_hex).ok_or_else(invalid)).collect()
            }
            Some(_) => Err(invalid()),
        })
        .collect()
}

/// The stored `execute`s of the intent output that names a source.
async fn stored_executes(service: &Service, intent: &Value) -> Result<Vec<FoundExecute>, ServiceError> {
    let Some(reference) = reference(intent) else { return Ok(Vec::new()) };
    let documents =
        Registry { chain: &service.chain }.intent_documents(core::slice::from_ref(&reference), WalletAge::NONE).await?;
    let Some(documents) = documents.first() else { return Ok(Vec::new()) };
    let interface = Interface::parse(&documents.interface.bytes).map_err(ServiceError::bad_document)?;

    if interface.output_intent_sources().map_err(ServiceError::bad_document)?.is_empty() {
        return Ok(Vec::new());
    }

    let described = Described::read(service, documents).await?;
    let outputs = described.interface.get("outputs").and_then(Value::as_array);
    let sourced = outputs.into_iter().flatten().find(|output| output.get("from").is_some());
    let Some(output) = sourced else { return Ok(Vec::new()) };

    described.stored_executes(service, intent, output).await
}

fn reference(intent: &Value) -> Option<IntentReference> {
    let range = |key: &str| intent.get(key).and_then(Value::as_str).and_then(|text| IdRange::parse(text).ok());

    Some(IntentReference {
        interface: range("interface")?,
        implementation: range("implementation")?,
        allow_unapproved: false,
    })
}

/// The intent's interface and implementation as JSON, which name each read and its binding.
struct Described {
    interface: Value,
    implementation: Value,
}

impl Described {
    async fn read(service: &Service, documents: &IntentDocuments) -> Result<Self, ServiceError> {
        let interface_bytes = &documents.interface.bytes;
        let implementation_bytes = &documents.implementation.bytes;
        let organizations = organizations(service, documents).await?;

        Ok(Self {
            interface: decompile_interface(interface_bytes, &organizations).map_err(ServiceError::bad_document)?,
            implementation: decompile_implementation(implementation_bytes, interface_bytes, &organizations)
                .map_err(ServiceError::bad_document)?,
        })
    }

    /// A position with empty bytes holds a stored message of another form, which has no `execute`.
    async fn stored_executes(
        &self,
        service: &Service,
        intent: &Value,
        output: &Value,
    ) -> Result<Vec<FoundExecute>, ServiceError> {
        let name = output.get("name").and_then(Value::as_str).unwrap_or_default();
        let source = self.source(intent, output)?;
        let answer = crate::read::approved(service, &source.request)
            .await
            .map_err(|error| needs_stored_execute(name, &error.message))?;
        let executes = match answer.pointer(&format!("/outputs/{}", source.output)) {
            Some(Value::Array(executes)) => executes.as_slice(),
            Some(execute) => core::slice::from_ref(execute),
            None => &[],
        };
        let executes = executes.iter().map(Value::as_str).collect::<Option<Vec<_>>>();
        let executes = executes.ok_or_else(|| needs_stored_execute(name, "the read returned no `execute`"))?;
        let mut found = Vec::with_capacity(executes.len());

        for data in executes.into_iter().filter(|data| !data.is_empty()) {
            let bytes = from_hex(data).ok_or_else(|| needs_stored_execute(name, "the read returned no hex data"))?;
            let call = Versioned::parse(&bytes).map_err(ServiceError::bad_document)?;
            let stored = StoredExecute::parse(call.bytes).map_err(ServiceError::bad_document)?;
            let stated = Versioned { versions: call.versions, bytes: stored.step().intent };
            let intent = crate::stated_intents::stated_intent_json(&service.chain, stated).await?;
            found.push(FoundExecute { data: data.to_owned(), intent });
        }

        match found.is_empty() {
            true => Err(needs_stored_execute(name, "the read returned no `execute`")),
            false => Ok(found),
        }
    }

    /// The read that the interface names for `output`, bound to the implementation's read and to the
    /// intent's inputs, and the name of its output that holds the stored `execute`.
    fn source(&self, intent: &Value, output: &Value) -> Result<ExecuteRead, ServiceError> {
        let name = output.get("name").and_then(Value::as_str).unwrap_or_default();
        let missing = |reason: &str| needs_stored_execute(name, reason);
        let from = output.get("from").and_then(Value::as_str).and_then(ReadOutput::parse);
        let from = from.ok_or_else(|| missing("the interface names no read output"))?;

        let reads = self.interface.get("reads").and_then(Value::as_array).into_iter().flatten();
        let read = reads.into_iter().find(|read| read.get("name").and_then(Value::as_str) == Some(from.read));
        let read = read.ok_or_else(|| missing("the interface names no such read"))?;
        let bound = self.implementation.pointer(&format!("/reads/{}", from.read)).and_then(Value::as_str);
        let bound = bound.ok_or_else(|| missing("the implementation binds no implementation of the read"))?;

        let request = ReadRequest {
            interface: read.get("interface").and_then(Value::as_str).unwrap_or_default().to_owned(),
            implementation: bound.to_owned(),
            inputs: read_inputs(read, intent),
            allow_unapproved: false,
            funder: None,
        };

        Ok(ExecuteRead { request, output: from.output.to_owned() })
    }
}

/// A read that gives a stored `execute`, and the name of the output that holds it.
struct ExecuteRead {
    request: ReadRequest,
    output: String,
}

/// `{reads.stored.outputs.execute}`, by its read and its output.
struct ReadOutput<'t> {
    read: &'t str,
    output: &'t str,
}

impl<'t> ReadOutput<'t> {
    fn parse(text: &'t str) -> Option<Self> {
        let inner = text.strip_prefix("{reads.")?.strip_suffix('}')?;
        let (read, output) = inner.split_once(".outputs.")?;

        Some(Self { read, output })
    }
}

/// Each bound input of the read: an input of the intent by `{inputs.<name>}`, or a literal.
fn read_inputs(read: &Value, intent: &Value) -> Map<String, Value> {
    let bound = read.get("inputs").and_then(Value::as_object).into_iter().flatten();

    bound
        .map(|(name, value)| {
            let input = value.as_str().and_then(|text| text.strip_prefix("{inputs.")?.strip_suffix('}'));
            let value = match input {
                Some(input) => intent.pointer(&format!("/inputs/{input}")).cloned().unwrap_or(Value::Null),
                None => value.clone(),
            };

            (name.clone(), value)
        })
        .collect()
}

/// The organization of each document that the interface and the implementation name. The two
/// documents name their own, and one read gives any other.
async fn organizations(service: &Service, documents: &IntentDocuments) -> Result<Organizations, ServiceError> {
    let interface = Interface::parse(&documents.interface.bytes).map_err(ServiceError::bad_document)?;
    let implementation = Implementation::parse(&documents.implementation.bytes).map_err(ServiceError::bad_document)?;
    let mut organizations = Organizations::from([
        (interface.id().publisher, documents.interface.organization.clone()),
        (implementation.id().publisher, documents.implementation.organization.clone()),
    ]);

    let reads = interface.reads().map_err(ServiceError::bad_document)?.iter().map(|read| read.interface.id.publisher);
    let bindings = implementation.read_bindings().map_err(ServiceError::bad_document)?;
    let named: Vec<Address> = reads
        .chain(bindings.iter().map(|binding| binding.implementation.id.publisher))
        .chain([implementation.implements().publisher])
        .filter(|publisher| !organizations.contains_key(publisher))
        .collect();

    if named.is_empty() {
        return Ok(organizations);
    }

    let accounts = service.chain.accounts(&named, Freshness::Published).await?;
    let names = named
        .into_iter()
        .zip(accounts)
        .filter_map(|(publisher, account)| Some((publisher, crate::resources::organization_name(&account?.data)?)));
    organizations.extend(names);

    Ok(organizations)
}

fn needs_stored_execute(output: &str, reason: &str) -> ServiceError {
    ServiceError::refused(
        ErrorCode::NeedsStoredExecute,
        format!(
            "the service cannot read the stored `execute` of output `{output}`: {reason}. Send its instruction data as \
             the intent's `storedExecutes`, a list of hex data."
        ),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use intents_compiler::Catalog;

    use super::*;

    const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass");
    const ORGANIZATION: Address = Address([7; 32]);

    fn described(interface: &str, implementation: &str) -> Described {
        let read = |path: &str| std::fs::read_to_string(format!("{DEFINITIONS}/{path}.json")).unwrap();
        let mut catalog = Catalog::default()
            .with_publisher("chewing.glass", ORGANIZATION)
            .compile_read_interfaces(std::path::Path::new(&format!("{DEFINITIONS}/interfaces")))
            .compile_read_implementations(std::path::Path::new(&format!("{DEFINITIONS}/implementations")));
        let interface = catalog.compile_interface(&read(interface)).unwrap().bytes.clone();
        let implementation = catalog.compile_implementation(&read(implementation)).unwrap().bytes.clone();
        let organizations = Organizations::from([(ORGANIZATION, "chewing.glass".to_owned())]);

        Described {
            interface: decompile_interface(&interface, &organizations).unwrap(),
            implementation: decompile_implementation(&implementation, &interface, &organizations).unwrap(),
        }
    }

    /// A vote's `transaction` output takes its stored `execute` from the `stored` read, which the
    /// implementation binds to `squads.v4.storedIntent`, with the vote's multisig and index.
    #[test]
    fn a_vote_reads_its_stored_execute_through_the_read_that_its_interface_names() {
        let vote = described("interfaces/multisig/approve", "implementations/squads/v4/approve");
        let intent = json!({ "inputs": { "member": "m", "multisig": "s", "transactionIndex": "7" } });
        let output = vote.interface["outputs"].as_array().and_then(|outputs| outputs.first()).unwrap();

        let source = vote.source(&intent, output).unwrap();

        assert_eq!(source.request.interface, "chewing.glass/multisig.storedIntent@^3");
        assert_eq!(source.request.implementation, "chewing.glass/squads.v4.storedIntent@^3");
        assert_eq!(Value::Object(source.request.inputs), json!({ "multisig": "s", "transactionIndex": "7" }));
        assert_eq!(source.output, "execute");
    }

    /// An `intent` output without a source needs the caller's stored `execute`.
    #[test]
    fn an_output_without_a_source_needs_the_callers_stored_execute() {
        let vote = described("interfaces/multisig/approve", "implementations/squads/v4/approve");
        let output = json!({ "name": "transaction", "type": "intent" });

        let refused = vote.source(&json!({ "inputs": {} }), &output).map(drop).unwrap_err();

        assert_eq!(refused.code, ErrorCode::NeedsStoredExecute);
    }
}
