//! Whether a read's `intent` output builds what the read says it builds (`DESIGN.md`, 4.20). From spec
//! 1.11 the output names a `bytes` output that holds the hash of the instructions, such as a
//! multisig's stored transaction, and an address output that pays the intent's rent. The service
//! builds the stated intent with that payer and compares the hash, so a client can name a stored
//! transaction by its intent only when the intent builds it.
//!
//! The answer adds `"matches"` to the intent's JSON: `true`, `false`, or `null` with `"unchecked"`, the
//! reason that the service could not build the intent. A read proves nothing, so a vote that takes
//! the intent as its witness still builds it, and `begin_intent` builds it again onchain.
//!
//! RPC: with the documents cached, a static recipe adds no call to the read, which takes one
//! `getMultipleAccounts`, unless it resolves an account from data. Cold, the stated intent's two
//! indexes take one more call. A program recipe adds one call for each builder round.

use serde_json::{Map, Value};

use intents_chain::Freshness;
use intents_client::fresh_address;
use intents_client::json::base58;
use intents_planner::{AccountMap, CheckStep, Funder, StatedCheck};
use intents_spec::Address;

use crate::error::ServiceError;
use crate::registry::{catalog, IntentReference, Registry};
use crate::Service;

/// A build takes at most 4 `read` address levels and 4 builder rounds for each part of a flow of 2.
const MAX_CHECK_ROUNDS: usize = 20;

/// What the read says that its `intent` output builds.
pub(crate) struct Claim {
    pub(crate) instructions_hash: [u8; 32],
    pub(crate) rent_payer: Address,
}

/// Adds `matches` to `stated`, the read's `intent` output as JSON. A refusal of the build answers
/// `null` with its reason. A failure of the RPC fails the read.
pub(crate) async fn add_match(
    service: &Service,
    stated: &mut Value,
    claim: &Claim,
    funder: Option<Funder>,
) -> Result<(), ServiceError> {
    let (matches, unchecked) = match builds(service, stated, claim, funder).await {
        Ok(matches) => (Value::Bool(matches), None),
        Err(error) if error.status.is_client_error() => (Value::Null, Some(Value::from(error.message))),
        Err(error) => return Err(error),
    };

    if let Some(fields) = stated.as_object_mut() {
        fields.insert("matches".to_owned(), matches);

        if let Some(reason) = unchecked {
            fields.insert("unchecked".to_owned(), reason);
        }
    }

    Ok(())
}

async fn builds(
    service: &Service,
    stated: &Value,
    claim: &Claim,
    funder: Option<Funder>,
) -> Result<bool, ServiceError> {
    let mut witness: Map<String, Value> = ["interface", "implementation", "inputs", "options"]
        .iter()
        .filter_map(|key| Some(((*key).to_owned(), stated.get(*key)?.clone())))
        .collect();
    witness.insert("rentPayer".to_owned(), Value::from(base58(&claim.rent_payer)));
    let witness = Value::Object(witness);

    let steps = crate::nested::step_intents(&service.chain, &witness).await?;
    let references = core::iter::once(&witness).chain(&steps).map(reference).collect::<Result<Vec<_>, _>>()?;
    let documents = Registry { chain: &service.chain }.intent_documents(&references).await?;
    let catalog = catalog(documents.iter().flat_map(|intent| [&intent.interface, &intent.implementation]))?;
    let compiled = crate::nested::compile_witnesses(&catalog, core::slice::from_ref(&witness), &[steps])?;
    let compiled = compiled.first().ok_or_else(|| ServiceError::refused("intent", "the intent does not compile"))?;
    let stated = compiled.as_witness();

    let funded = service.simulation_fee_payer().unwrap_or(claim.rent_payer);
    let funder = funder.unwrap_or(Funder::Account(funded));
    let mut check = StatedCheck::new(&stated, claim.instructions_hash, funder, fresh_address())?;
    let mut accounts = AccountMap::default();

    for _ in 0..MAX_CHECK_ROUNDS {
        match check.next(&accounts)? {
            CheckStep::Fetch(addresses) => {
                let fetched = service.chain.accounts(&addresses, Freshness::Live).await?;
                accounts.insert_fetched(&addresses, fetched);
            }
            CheckStep::Simulate(simulation) => {
                check.simulated(service.chain.simulate(&simulation, &accounts).await?)?
            }
            CheckStep::Done(matches) => return Ok(matches),
        }
    }

    Err(ServiceError::refused("intent", format!("the build needs more than {MAX_CHECK_ROUNDS} rounds")))
}

fn reference(intent: &Value) -> Result<IntentReference, ServiceError> {
    let range = |key: &str| {
        let text = intent.get(key).and_then(Value::as_str).unwrap_or_default();

        intents_compiler::IdRange::parse(text).map_err(ServiceError::invalid_request)
    };

    Ok(IntentReference {
        interface: range("interface")?,
        implementation: range("implementation")?,
        allow_unapproved: false,
    })
}
