use base64::Engine as _;
use intents_engine::{blank_private_inputs, Payers};
use intents_planner::{
    json::{base58, from_base58, from_hex},
    passed_steps, Instruction, PassedStep, Reviewer, REGISTRY_PROGRAM,
};
use intents_spec::{Address, Implementation, Intent, Interface, Versioned, EXECUTE};
use serde_json::{json, Value};

use crate::request_documents::{
    compile_requested, error, nested_request, Bound, PassedIntent, RequestedIntent, VersionAddresses,
};
use crate::review::{address, Review};
use crate::verification::{verify_decoded, Decoded, Step};
use crate::Input;

pub(crate) fn review(input: &Input, decoded: &Decoded, request: &Value) -> Result<Review, String> {
    let plan = request.get("request").ok_or("the signing review needs the local request")?;
    if plan.get("wallet").is_some() || plan.get("execution").is_some() {
        return Err("the local request requires a relay transaction".to_owned());
    }

    let policy = PaymentPolicy::from_plan(plan)?;
    policy.check(decoded)?;
    let payers = Payers { fee: &policy.fee, rent: &policy.rent };

    let wire_signers = decoded.wire.signers();
    let used_signers = decoded.transaction.signers();
    if wire_signers.len() != used_signers.len() || !wire_signers.iter().all(|key| used_signers.contains(key)) {
        return Err("the transaction header requires an unrelated signer".to_owned());
    }

    // A step reads another step by its position in one `execute`, so the positions in the request
    // and in the transaction must be the same.
    let executes: Vec<&Instruction> = decoded.transaction.instructions.iter().filter(|ix| is_execute(ix)).collect();
    let [execute] = executes.as_slice() else { return Err("the transaction is not one checked `execute`".to_owned()) };
    let steps = passed_steps(execute).map_err(error)?;
    let expected = plan.get("intents").and_then(Value::as_array).ok_or("the request has no intents")?;

    let book = plan
        .get("labels")
        .map(|book| book.as_str().and_then(from_base58).ok_or("the requested label book is invalid"))
        .transpose()?;
    if steps.len() != expected.len() {
        return Err("the transaction has another number of checked intents".to_owned());
    }

    let passed: Vec<PassedIntent<'_>> =
        steps.iter().map(|step| PassedIntent { intent: step.intent, versions: step.versions }).collect();
    let requested = match compile_requested(input, &expected.iter().collect::<Vec<_>>(), &passed, payers)? {
        Bound::Fetch(addresses) => return Ok(Review::Fetch(addresses)),
        Bound::Known(requested) => requested,
    };

    for ((step, whole), expected) in steps.iter().zip(&requested).zip(expected) {
        check_step(input, step, whole, expected, payers)?;
    }

    let allowed = requested_signers(input, &requested, payers)?;
    let known: Vec<Vec<u8>> = requested.into_iter().map(|whole| whole.bytes).collect();

    // The local request names the account that the page signs as, as the planner read it.
    let reviewer: Vec<Address> = plan
        .get("reviewer")
        .map(|reviewer| reviewer.as_str().and_then(from_base58).ok_or("the requested reviewer is invalid"))
        .transpose()?
        .into_iter()
        .collect();
    match verify_decoded(input, decoded, &known, Reviewer::of(&reviewer)).map_err(error)? {
        Step::Fetch(addresses) => Ok(Review::Fetch(addresses)),
        Step::Verified(verified) if verified.books.iter().any(|named| Some(*named) != book) => {
            Err("the transaction names another label book than the request".to_owned())
        }
        Step::Verified(verified) if verified.unverified.is_empty() => Ok(Review::Done(json!({
            "verified": intents_planner::json::verified_json(&verified),
            "signers": wire_signers.iter().filter(|key| allowed.contains(key)).map(base58).collect::<Vec<_>>(),
            "known": known.iter().map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes)).collect::<Vec<_>>(),
            "book": book.as_ref().map(base58),
        }))),
        Step::Verified(_) => Err("the transaction contains instructions outside the checked intents".to_owned()),
    }
}

struct PaymentPolicy {
    fee: Address,
    rent: Address,
    priority_limit_lamports: u64,
}

impl PaymentPolicy {
    fn from_plan(plan: &Value) -> Result<Self, String> {
        let payers = plan.get("payers").ok_or("the request has no payers")?;
        let fee = address(payers, "fee")?;
        let rent = match payers.get("rent") {
            Some(_) => address(payers, "rent")?,
            None => fee,
        };
        let priority = plan.pointer("/options/priorityFeeLamports");
        let priority_limit_lamports = match priority {
            None => 0,
            Some(value) => value
                .as_u64()
                .or_else(|| value.as_str().and_then(|value| value.parse::<u64>().ok()))
                .ok_or("the requested priority fee is invalid")?,
        };

        Ok(Self { fee, rent, priority_limit_lamports })
    }

    fn check(&self, decoded: &Decoded) -> Result<(), String> {
        if self.fee != decoded.transaction.fee_payer {
            return Err("the transaction has another fee payer".to_owned());
        }

        if decoded.transaction.priority_fee_lamports > self.priority_limit_lamports {
            return Err("the priority fee exceeds the locally requested amount".to_owned());
        }

        Ok(())
    }
}

fn requested_signers(input: &Input, requested: &[RequestedIntent], payers: Payers<'_>) -> Result<Vec<Address>, String> {
    let mut allowed = vec![*payers.fee, *payers.rent];

    for whole in requested {
        allowed.extend(whole.signer_inputs(input, payers)?.into_iter().map(|signer| signer.address));
    }

    Ok(allowed)
}

fn is_execute(instruction: &Instruction) -> bool {
    instruction.program == REGISTRY_PROGRAM && instruction.data.starts_with(&EXECUTE)
}

/// Requires that `step` holds the requested intent, with its private inputs blanked.
fn check_step(
    input: &Input,
    step: &PassedStep<'_>,
    whole: &RequestedIntent,
    expected: &Value,
    payers: Payers<'_>,
) -> Result<(), String> {
    if step.rent_payer != *payers.rent {
        return Err("the transaction has another rent payer".to_owned());
    }

    let documents = VersionAddresses::from(step.versions).documents(input)?;
    let interface = Interface::parse(documents.interface).map_err(error)?;
    let implementation = Implementation::parse(documents.implementation).map_err(error)?;
    let mut compared = whole.bytes.clone();
    blank_private_inputs(&mut compared, &interface, &implementation).map_err(error)?;
    if compared != step.intent || whole.chained != step.chained {
        return Err("the transaction changes the requested intent inputs or options".to_owned());
    }

    check_stored_executes(input, step, expected)
}

/// A vote approves only the stored `execute`s that the request names. `verify_decoded` compares the
/// nested call of a proposal with its stated intent.
fn check_stored_executes(input: &Input, step: &PassedStep<'_>, expected: &Value) -> Result<(), String> {
    let intent = Intent::parse(step.intent).map_err(error)?;
    let documents = VersionAddresses::from(step.versions).documents(input)?;
    let interface = Interface::parse(documents.interface).map_err(error)?;

    if nested_request(&interface, &intent, expected)?.is_some() {
        return Ok(());
    }

    let requested = expected.get("storedExecutes").and_then(Value::as_array).into_iter().flatten();
    let requested = requested
        .map(|data| data.as_str().and_then(from_hex).ok_or("the request's `storedExecutes` hold no hex data"))
        .collect::<Result<Vec<_>, _>>()?;

    let passed: Vec<Vec<u8>> = step.nested.iter().map(Versioned::to_vec).collect();
    if requested != passed {
        return Err("the transaction approves another stored `execute` than the request".to_owned());
    }

    Ok(())
}
