use base64::Engine as _;
use sdp_intents_compiler::Catalog;
use sdp_intents_engine::{blank_private_inputs, Payers, Recipe};
use sdp_intents_planner::{
    json::{base58, from_base58},
    witnessed_requests, Instruction, REGISTRY_PROGRAM,
};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::{verify_args::VerifyArgsView, Address, Implementation, Intent, Interface, RecipeKind};
use serde_json::{json, Value};

use crate::amounts::{base_unit_request, AmountReview};
use crate::owner_review::{address, Review};
use crate::request_documents::{compile_requested, error, nested_request, VersionAddresses};
use crate::verification::{verify_decoded, Decoded, Step};
use crate::Input;

const RENT_PAYER: usize = 2;

pub(crate) fn review(input: &Input, decoded: &Decoded, request: &Value) -> Result<Review, String> {
    if request.pointer("/flow/kind").and_then(Value::as_str) == Some("complete") {
        return Err("the requested operation already completed".to_owned());
    }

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

    let instructions: Vec<&Instruction> = decoded.transaction.instructions.iter().filter(|ix| is_verify(ix)).collect();
    let expected = plan.get("intents").and_then(Value::as_array).ok_or("the request has no intents")?;
    if instructions.is_empty() {
        return Err("the transaction has no checked intents".to_owned());
    }

    let book = plan
        .get("labels")
        .map(|book| book.as_str().and_then(from_base58).ok_or("the requested label book is invalid"))
        .transpose()?;
    let mut known = Vec::new();
    let flow = match flow_transaction(&instructions)? {
        Some(steps) => {
            let [expected] = expected.as_slice() else {
                return Err("the request has another number of intents".to_owned());
            };

            match crate::flow_review::bind(input, request, &steps, expected, payers)? {
                crate::flow_review::Binding::Fetch(addresses) => return Ok(Review::Fetch(addresses)),
                crate::flow_review::Binding::Known(binding) => {
                    known = binding.intents;
                    Some(binding.progress)
                }
            }
        }
        None if request.pointer("/flow/key").and_then(Value::as_str).is_some() => {
            return Err("the transaction leaves the requested flow".to_owned());
        }
        None if instructions.len() != expected.len() => {
            return Err("the transaction has another number of checked intents".to_owned());
        }
        None => {
            for (instruction, expected) in instructions.into_iter().zip(expected) {
                match bind(input, instruction, expected, payers)? {
                    Binding::Fetch(addresses) => return Ok(Review::Fetch(addresses)),
                    Binding::Known(whole) => known.push(whole),
                }
            }

            None
        }
    };

    let allowed = requested_signers(input, &known, payers)?;

    match verify_decoded(input, decoded, &known, book.as_ref()).map_err(error)? {
        Step::Fetch(addresses) => Ok(Review::Fetch(addresses)),
        Step::Verified(verified) if verified.unverified.is_empty() => Ok(Review::Done(json!({
            "verified": sdp_intents_planner::json::verified_json(&verified),
            "signers": wire_signers.iter().filter(|key| allowed.contains(key)).map(base58).collect::<Vec<_>>(),
            "known": known.iter().map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes)).collect::<Vec<_>>(),
            "book": book.as_ref().map(base58),
            "flow": flow,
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

fn requested_signers(input: &Input, known: &[Vec<u8>], payers: Payers<'_>) -> Result<Vec<Address>, String> {
    let mut allowed = vec![*payers.fee, *payers.rent];

    for bytes in known {
        let intent = Intent::parse(bytes).map_err(error)?;
        let documents = VersionAddresses::for_intent(&intent)?.documents(input)?;
        let recipe = Recipe::parse(documents.interface, documents.implementation, bytes, payers).map_err(error)?;
        if recipe.implementation().recipe().map_err(error)? != RecipeKind::Flow {
            let signers =
                recipe.present_signer_inputs().map_err(error)?.collect::<Result<Vec<_>, _>>().map_err(error)?;
            allowed.extend(signers);
        }
    }

    Ok(allowed)
}

fn flow_transaction<'a>(instructions: &[&'a Instruction]) -> Result<Option<Vec<crate::flow_review::Step<'a>>>, String> {
    let steps = instructions
        .iter()
        .map(|instruction| crate::flow_review::Step::read(instruction))
        .collect::<Result<Vec<_>, _>>()?;

    if steps.iter().all(Option::is_none) {
        return Ok(None);
    }

    steps
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .map(Some)
        .ok_or("the message mixes flow and standalone intents".to_owned())
}

fn is_verify(instruction: &Instruction) -> bool {
    instruction.program == REGISTRY_PROGRAM && instruction.data.starts_with(&instruction_discriminator("verify_intent"))
}

pub(crate) enum Binding {
    Fetch(Vec<sdp_intents_spec::Address>),
    Known(Vec<u8>),
}

fn bind(input: &Input, instruction: &Instruction, expected: &Value, payers: Payers<'_>) -> Result<Binding, String> {
    if instruction.accounts.get(RENT_PAYER).map(|meta| &meta.address) != Some(payers.rent) {
        return Err("the transaction has another rent payer".to_owned());
    }

    let args = VerifyArgsView::parse(&instruction.data).map_err(error)?;
    if args.is_flow_step() {
        return Err("the signing review cannot establish the local flow position".to_owned());
    }

    let witnesses = witnessed_requests(instruction).map_err(error)?;
    let expected_witnesses = match expected.get("witnesses") {
        Some(value) => value.as_array().ok_or("the request has invalid output witnesses")?.as_slice(),
        None => &[],
    };
    if witnesses.len() != expected_witnesses.len() {
        return Err("the transaction has another number of output witnesses".to_owned());
    }

    for (witness, expected) in witnesses.iter().zip(expected_witnesses) {
        let payer = address(expected, "rentPayer")?;
        if payer != witness.rent_payer {
            return Err("the output witness names another rent payer".to_owned());
        }

        let mut expected = expected.as_object().cloned().ok_or("the output witness is invalid")?;
        expected.remove("rentPayer");
        let expected = Value::Object(expected);
        let payers = Payers { fee: &payer, rent: &payer };
        match whole_request(input, witness.intent, &expected, payers)? {
            Binding::Fetch(addresses) => return Ok(Binding::Fetch(addresses)),
            Binding::Known(whole) if whole == witness.intent => {}
            Binding::Known(_) => return Err("the output witness changes the locally requested intent".to_owned()),
        }
    }

    whole_request(input, args.intent, expected, payers)
}

pub(crate) fn whole_request(
    input: &Input,
    bytes: &[u8],
    expected: &Value,
    payers: Payers<'_>,
) -> Result<Binding, String> {
    let intent = Intent::parse(bytes).map_err(error)?;
    let versions = VersionAddresses::for_intent(&intent)?;
    let missing = input.missing(versions.all());
    if !missing.is_empty() {
        return Ok(Binding::Fetch(missing));
    }

    let documents = versions.documents(input)?;
    let whole = match compile_against_versions(input, &intent, &documents, expected, payers)? {
        Binding::Fetch(addresses) => return Ok(Binding::Fetch(addresses)),
        Binding::Known(whole) => whole,
    };
    let interface = Interface::parse(documents.interface).map_err(error)?;
    let implementation = Implementation::parse(documents.implementation).map_err(error)?;
    let mut compared = whole.clone();
    blank_private_inputs(&mut compared, &interface, &implementation).map_err(error)?;
    if compared != bytes {
        return Err("the transaction changes the requested intent inputs or options".to_owned());
    }

    Ok(Binding::Known(whole))
}

pub(crate) fn compile_against_versions(
    input: &Input,
    intent: &Intent<'_>,
    documents: &crate::request_documents::Documents<'_>,
    expected: &Value,
    payers: Payers<'_>,
) -> Result<Binding, String> {
    let interface = Interface::parse(documents.interface).map_err(error)?;
    let catalog = documents.bind_request(Catalog::default(), intent, expected)?;
    let catalog = match nested_request(&interface, intent, expected)? {
        Some(nested) => {
            let missing = input.missing(nested.versions.all());
            if !missing.is_empty() {
                return Ok(Binding::Fetch(missing));
            }

            nested.versions.documents(input)?.bind_request(catalog, &nested.intent, nested.expected)?
        }
        None => catalog,
    };

    let expected = match base_unit_request(input, &catalog, expected, payers)? {
        AmountReview::Fetch(addresses) => return Ok(Binding::Fetch(addresses)),
        AmountReview::Request(expected) => expected,
    };

    Ok(Binding::Known(compile_requested(&catalog, expected)?))
}
