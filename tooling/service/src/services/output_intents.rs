//! The output intent of each intent output that a request leaves out (`DESIGN.md`, 4.21). An
//! interface names the read whose `intent` output is an output's output intent. The read interface's
//! check of that output names the address output that pays the output intent's rent. The service runs
//! that read with the implementation's read binding, so a vote needs no output intent from its caller.
//!
//! A read proves nothing. The planner builds the output intent and compares its instructions with the
//! output, and `begin_intent` does so again onchain, so a wrong read makes the plan fail. The
//! service runs the read only with an approved implementation (`read::approved`).
//!
//! RPC: the intent's documents, which planning reads anyway, at most one read of organizations
//! that the documents do not name, then the read's own calls (`read.rs`), whose documents the
//! check of the rent payer reads again from the cache.

use serde_json::{Map, Value};

use intents_chain::Freshness;
use intents_compiler::{decompile_implementation, decompile_interface, IdRange, Organizations};
use intents_spec::{Address, Implementation, Interface, SpecError};

use crate::error::ServiceError;
use crate::registry::{IntentDocuments, IntentReference, Registry};
use crate::requests::planning::ReadRequest;
use crate::Service;

/// Puts the found output intents in each intent of `request` that holds no `output_intents`. Answers the
/// output intents that it put in each intent, in the order of the intents.
pub(crate) async fn add_output_intents(
    service: &Service,
    request: &mut Value,
) -> Result<Vec<Option<Value>>, ServiceError> {
    let intents = request.get_mut("intents").and_then(Value::as_array_mut).map(Vec::as_mut_slice).unwrap_or_default();
    let mut found = Vec::with_capacity(intents.len());

    for intent in intents.iter_mut() {
        let given = intent
            .get("outputIntents")
            .and_then(Value::as_array)
            .is_some_and(|output_intents| !output_intents.is_empty());
        let output_intents = match given {
            true => Vec::new(),
            false => intent_output_intents(service, intent).await?,
        };

        if output_intents.is_empty() {
            found.push(None);
            continue;
        }

        if let Some(fields) = intent.as_object_mut() {
            fields.insert("outputIntents".to_owned(), Value::Array(output_intents.clone()));
        }

        found.push(Some(Value::Array(output_intents)));
    }

    Ok(found)
}

/// The output intent of each intent output that names a source, in the order of the outputs.
async fn intent_output_intents(service: &Service, intent: &Value) -> Result<Vec<Value>, ServiceError> {
    let Some(reference) = reference(intent) else { return Ok(Vec::new()) };
    let documents = Registry { chain: &service.chain }.intent_documents(core::slice::from_ref(&reference)).await?;
    let Some(documents) = documents.first() else { return Ok(Vec::new()) };
    let interface = Interface::parse(&documents.interface.bytes).map_err(ServiceError::bad_document)?;

    if interface.output_intent_sources().map_err(ServiceError::bad_document)?.is_empty() {
        return Ok(Vec::new());
    }

    let described = Described::read(service, documents).await?;
    let outputs = described.interface.get("outputs").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut output_intents = Vec::new();

    for output in outputs.iter().filter(|output| output.get("from").is_some()) {
        output_intents.push(described.output_intent(service, intent, output).await?);
    }

    Ok(output_intents)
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

    /// The output intent of `output`: the read's `intent` output, with the rent payer that its check names.
    async fn output_intent(&self, service: &Service, intent: &Value, output: &Value) -> Result<Value, ServiceError> {
        let name = output.get("name").and_then(Value::as_str).unwrap_or_default();
        let source = self.source(intent, output)?;
        let answer = crate::read::approved(service, &source.request)
            .await
            .map_err(|error| needs_output_intent(name, &error.message))?;
        let rent_payer = rent_payer_output(service, &source).await?;
        let rent_payer = rent_payer.ok_or_else(|| needs_output_intent(name, "the read's check names no rent payer"))?;
        let outputs = answer.get("outputs").and_then(Value::as_object);
        let stated = outputs.and_then(|outputs| outputs.get(&source.intent)).and_then(Value::as_object);
        let payer = outputs.and_then(|outputs| outputs.get(&rent_payer)).cloned();
        let (Some(stated), Some(payer)) = (stated, payer) else {
            return Err(needs_output_intent(name, "the read returned no intent"));
        };

        let fields = ["interface", "implementation", "inputs", "options"];
        let mut output_intent: Map<String, Value> =
            fields.iter().filter_map(|key| Some(((*key).to_owned(), stated.get(*key)?.clone()))).collect();
        output_intent.insert("rentPayer".to_owned(), payer);

        Ok(Value::Object(output_intent))
    }

    /// The read that the interface names for `output`, bound to the implementation's read and to the
    /// intent's inputs, and the name of its `intent` output that gives the output intent.
    fn source(&self, intent: &Value, output: &Value) -> Result<OutputIntentRead, ServiceError> {
        let name = output.get("name").and_then(Value::as_str).unwrap_or_default();
        let missing = |reason: &str| needs_output_intent(name, reason);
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

        Ok(OutputIntentRead { request, intent: from.output.to_owned() })
    }
}

/// A read that gives an output intent, and the name of its `intent` output.
struct OutputIntentRead {
    request: ReadRequest,
    intent: String,
}

/// The name of the read's output that pays the output intent's rent, which the read interface's check of
/// the `intent` output names. `None` when the output has no check.
async fn rent_payer_output(service: &Service, source: &OutputIntentRead) -> Result<Option<String>, ServiceError> {
    let range = |text: &str| IdRange::parse(text).map_err(ServiceError::invalid_request);
    let reference = IntentReference {
        interface: range(&source.request.interface)?,
        implementation: range(&source.request.implementation)?,
        allow_unapproved: false,
    };
    let documents = Registry { chain: &service.chain }.intent_documents(core::slice::from_ref(&reference)).await?;
    let Some(documents) = documents.first() else { return Ok(None) };
    let interface = Interface::parse(&documents.interface.bytes).map_err(ServiceError::bad_document)?;

    checked_rent_payer(&interface, &source.intent).map_err(ServiceError::bad_document)
}

/// The output that the check of output `intent` names as its rent payer.
fn checked_rent_payer(interface: &Interface<'_>, intent: &str) -> Result<Option<String>, SpecError> {
    let outputs = interface.outputs()?;
    let names = outputs.iter().map(|output| interface.text(output.name)).collect::<Result<Vec<_>, _>>()?;
    let Some(index) = names.iter().position(|name| *name == intent.as_bytes()) else { return Ok(None) };
    let Some(check) =
        interface.intent_check(intents_spec::Index::new(u8::try_from(index).map_err(|_| SpecError::BadIndex)?))?
    else {
        return Ok(None);
    };
    let payer = names.get(usize::from(check.rent_payer)).ok_or(SpecError::BadIndex)?;

    Ok(Some(String::from_utf8_lossy(payer).into_owned()))
}

/// `{reads.stored.outputs.intent}`, by its read and its output.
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

fn needs_output_intent(output: &str, reason: &str) -> ServiceError {
    ServiceError::refused(
        "needsOutputIntent",
        format!(
            "the service cannot read the output_intent of output `{output}`: {reason}. Send the intent that the output \
             holds in the intent's `output_intents`, with the account that pays its rent as `rentPayer`."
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

    /// A vote's `transaction` output takes its output intent from the `stored` read, which the
    /// implementation binds to `squads.v4.storedIntent`, with the vote's multisig and index.
    #[test]
    fn a_vote_reads_its_output_intent_through_the_read_that_its_interface_names() {
        let vote = described("interfaces/multisig/approve", "implementations/squads/v4/approve");
        let intent = json!({ "inputs": { "member": "m", "multisig": "s", "transactionIndex": "7" } });
        let output = vote.interface["outputs"].as_array().and_then(|outputs| outputs.first()).unwrap();

        let source = vote.source(&intent, output).unwrap();

        assert_eq!(source.request.interface, "chewing.glass/multisig.storedIntent@^2");
        assert_eq!(source.request.implementation, "chewing.glass/squads.v4.storedIntent@^2.0.3");
        assert_eq!(Value::Object(source.request.inputs), json!({ "multisig": "s", "transactionIndex": "7" }));
        assert_eq!(source.intent, "intent");
    }

    /// The stored intent's check names the vault output that pays the output intent's rent.
    #[test]
    fn the_rent_payer_is_the_output_that_the_reads_check_names() {
        let text = std::fs::read_to_string(format!("{DEFINITIONS}/interfaces/multisig/storedIntent.json")).unwrap();
        let mut catalog = Catalog::default().with_publisher("chewing.glass", ORGANIZATION);
        let bytes = catalog.compile_interface(&text).unwrap().bytes.clone();
        let interface = Interface::parse(&bytes).unwrap();

        assert_eq!(checked_rent_payer(&interface, "intent"), Ok(Some("rentPayer".to_owned())));
        assert_eq!(checked_rent_payer(&interface, "rentPayer"), Ok(None));
    }

    /// An `intent` output without a source needs the caller's output intent.
    #[test]
    fn an_output_without_a_source_needs_the_callers_output_intent() {
        let vote = described("interfaces/multisig/approve", "implementations/squads/v4/approve");
        let output = json!({ "name": "transaction", "type": "intent" });

        let refused = vote.source(&json!({ "inputs": {} }), &output).map(drop).unwrap_err();

        assert_eq!(refused.code, "needsOutputIntent");
    }
}
