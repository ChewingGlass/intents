use base64::Engine as _;
use sdp_intents_engine::{blank_flow_intent, blank_private_inputs, Payers};
use sdp_intents_planner::{witnessed_requests, Instruction};
use sdp_intents_spec::verify_args::VerifyArgsView;
use sdp_intents_spec::{
    check_step_binding, Address, Implementation, Intent, Interface, StepBinding, ValueRef, ValueSource, RECOVERY_BIT,
};
use serde_json::{json, Value};

use crate::owner_review::{number, text};
use crate::registry_review::{compile_against_versions, Binding as RequestBinding};
use crate::request_documents::{error, VersionAddresses};
use crate::Input;

const RENT_PAYER: usize = 2;

pub(crate) struct Step<'a> {
    instruction: &'a Instruction,
    raw: &'a [u8],
    outer: &'a [u8],
    position: u8,
    recovery: bool,
}

impl<'a> Step<'a> {
    pub(crate) fn read(instruction: &'a Instruction) -> Result<Option<Self>, String> {
        let args = VerifyArgsView::parse(&instruction.data).map_err(error)?;

        Ok(args.flow.split_first().map(|(position, outer)| Self {
            instruction,
            raw: args.intent,
            outer,
            position: position & !RECOVERY_BIT,
            recovery: position & RECOVERY_BIT != 0,
        }))
    }
}

pub(crate) enum Binding {
    Fetch(Vec<Address>),
    Known(BoundFlow),
}

pub(crate) struct BoundFlow {
    pub(crate) intents: Vec<Vec<u8>>,
    pub(crate) progress: Value,
}

pub(crate) fn bind(
    input: &Input,
    request: &Value,
    steps: &[Step<'_>],
    expected: &Value,
    payers: Payers<'_>,
) -> Result<Binding, String> {
    let first = steps.first().ok_or("the message has no flow step")?;
    check_position(request, steps, first)?;
    if expected.get("witnesses").is_some_and(|value| !value.as_array().is_some_and(Vec::is_empty)) {
        return Err("the flow review has no matching output witnesses".to_owned());
    }

    let outer = Intent::parse(first.outer).map_err(error)?;
    let versions = VersionAddresses::for_intent(&outer)?;
    let missing = input.missing(versions.all());
    if !missing.is_empty() {
        return Ok(Binding::Fetch(missing));
    }

    let documents = versions.documents(input)?;
    let whole = match compile_against_versions(input, &outer, &documents, expected, payers)? {
        RequestBinding::Fetch(addresses) => return Ok(Binding::Fetch(addresses)),
        RequestBinding::Known(whole) => whole,
    };
    let flow = Implementation::parse(documents.implementation).map_err(error)?;
    let interface = Interface::parse(documents.interface).map_err(error)?;
    let outer = Intent::parse(&whole).map_err(error)?;
    let requested = RequestedFlow { interface, implementation: flow, outer, bytes: &whole };
    let mut known = Vec::new();

    for step in steps {
        match bind_step(input, &requested, step, payers)? {
            RequestBinding::Fetch(addresses) => return Ok(Binding::Fetch(addresses)),
            RequestBinding::Known(bytes) => known.push(bytes),
        }
    }

    let key = base64::engine::general_purpose::STANDARD.encode(&whole);
    let prior = request.pointer("/flow/key").and_then(Value::as_str);
    if prior.is_some_and(|prior| prior != key) {
        return Err("the transaction changes the flow from an earlier approval".to_owned());
    }

    known.push(whole);
    let progress = json!({ "start": first.position, "count": steps.len(), "recovery": first.recovery, "key": key });

    Ok(Binding::Known(BoundFlow { intents: known, progress }))
}

fn check_position(request: &Value, steps: &[Step<'_>], first: &Step<'_>) -> Result<(), String> {
    let cursor = request.get("flow").ok_or("the request has no local flow position")?;
    let next = u8::try_from(number(cursor, "next")?).map_err(error)?;
    let recovering = match text(cursor, "kind")? {
        "forward" => false,
        "recovery" => true,
        _ => return Err("the local flow cannot sign another step".to_owned()),
    };
    let position = if recovering { next.checked_sub(1).ok_or("no landed flow step can recover")? } else { next };
    if first.position != position
        || first.recovery != recovering
        || (recovering && steps.len() != 1)
        || (0u8..)
            .zip(steps)
            .any(|(offset, step)| step.recovery != recovering || Some(step.position) != position.checked_add(offset))
    {
        return Err("the transaction changes the local flow position or recovery choice".to_owned());
    }

    Ok(())
}

struct RequestedFlow<'a> {
    interface: Interface<'a>,
    implementation: Implementation<'a>,
    outer: Intent<'a>,
    bytes: &'a [u8],
}

fn bind_step(
    input: &Input,
    requested: &RequestedFlow<'_>,
    step: &Step<'_>,
    payers: Payers<'_>,
) -> Result<RequestBinding, String> {
    if step.instruction.accounts.get(RENT_PAYER).map(|meta| &meta.address) != Some(payers.rent)
        || !witnessed_requests(step.instruction).map_err(error)?.is_empty()
    {
        return Err("the flow step has another rent payer or output witnesses".to_owned());
    }

    let held = Intent::parse(step.raw).map_err(error)?;
    let versions = VersionAddresses::for_intent(&held)?;
    let missing = input.missing(versions.all());
    if !missing.is_empty() {
        return Ok(RequestBinding::Fetch(missing));
    }

    let documents = versions.documents(input)?;
    let step_impl = Implementation::parse(documents.implementation).map_err(error)?;
    let step_interface = Interface::parse(documents.interface).map_err(error)?;
    let private = step_impl.private_inputs().map_err(error)?;
    let mut blanked_outer = requested.bytes.to_vec();
    blank_flow_intent(
        &mut blanked_outer,
        &requested.interface,
        &requested.implementation,
        step.position,
        step.recovery,
        private,
    )
    .map_err(error)?;
    if blanked_outer != step.outer || held.options().map_err(error)? != requested.outer.options().map_err(error)? {
        return Err("the transaction changes the requested flow inputs or options".to_owned());
    }

    let binding = StepBinding {
        flow: requested.implementation,
        flow_intent: requested.outer,
        step: step.position,
        recovery: step.recovery,
        fee_payer: payers.fee,
        rent_payer: payers.rent,
        blanked: 0,
    };
    let whole = restore_step(&binding, &held, step.raw, private)?;
    check_step_binding(&binding, &Intent::parse(&whole).map_err(error)?)
        .map_err(|_| "the step changes a flow input")?;

    let mut compared = whole.clone();
    blank_private_inputs(&mut compared, &step_interface, &step_impl).map_err(error)?;
    if compared != step.raw {
        return Err("the flow step changes a private input's representation".to_owned());
    }

    Ok(RequestBinding::Known(whole))
}

fn restore_step(binding: &StepBinding<'_>, held: &Intent<'_>, bytes: &[u8], private: u64) -> Result<Vec<u8>, String> {
    let flow = binding.flow;
    let named = flow.steps().map_err(error)?.get(usize::from(binding.step)).ok_or("the flow step is missing")?;
    let arguments =
        if binding.recovery { flow.recover_inputs(named) } else { flow.step_inputs(named) }.map_err(error)?;
    let mut whole = bytes.to_vec();

    for (argument, index) in arguments.iter().zip(0u8..) {
        if private.checked_shr(u32::from(index)).is_none_or(|bits| bits & 1 == 0) {
            continue;
        }

        let range = held.input_range(index).map_err(error)?;
        let value = ValueRef::try_from(argument.value).map_err(error)?;
        let given = match value.source {
            ValueSource::Input => binding.flow_intent.input(value.index).map_err(error)?,
            ValueSource::Payer if value.index == 0 => &binding.fee_payer.0,
            ValueSource::Payer => &binding.rent_payer.0,
            ValueSource::Literal => {
                let literal =
                    flow.literals().map_err(error)?.get(usize::from(value.index)).ok_or("a flow literal is missing")?;

                flow.text(literal.bytes).map_err(error)?
            }
            ValueSource::None => &[0],
            ValueSource::Output
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::ImplementationInput
            | ValueSource::StatedBuild => return Err("a dynamic private flow value has no local binding".to_owned()),
        };

        let field =
            whole.get_mut(range).filter(|field| field.len() == given.len()).ok_or("the flow input size differs")?;
        field.copy_from_slice(given);
    }

    Ok(whole)
}
