use super::{
    build,
    progress::{Attempt, Expiry, PlannedStep, Progress},
    sign, sign_step,
    versions::{check_exact, missing_pin},
    Built, PlanTarget,
};
use crate::{
    planning::{Prepared, StepContext, StepInput},
    requests::plan::PlanRequest,
    Service, ServiceError,
};
use serde_json::Value;

/// The request as one plan request, with each intent at the exact versions that `progress` pins.
pub(super) fn plan_target<'n>(progress: &Progress, names: &'n [String]) -> Result<PlanTarget<'n>, ServiceError> {
    Ok(PlanTarget { request: pinned_request(progress)?, names })
}

fn pinned_request(progress: &Progress) -> Result<PlanRequest, ServiceError> {
    let mut request = progress.request.clone();
    let pins = &progress.pins.request;

    if request.intents.len() != pins.len() {
        return Err(missing_pin());
    }

    for (intent, pair) in request.intents.iter_mut().zip(pins) {
        check_exact(&intent.interface, &pair.interface)?;
        check_exact(intent.implementation.as_deref().ok_or_else(missing_pin)?, &pair.implementation)?;
        intent.interface = pair.interface.clone();
        intent.implementation = Some(pair.implementation.clone());
    }

    Ok(request)
}

/// The `sign` of the request, or the `build` that the caller's wallet answers before it can plan.
pub(super) async fn plan_intent(
    service: &Service,
    progress: &mut Progress,
    target: PlanTarget<'_>,
    built: Option<Built>,
    tamper: bool,
) -> Result<Value, ServiceError> {
    let PlanTarget { request, names } = target;
    let name = names.first().map(String::as_str).unwrap_or_default();
    let built = built.map(|Built { answer }| answer);
    let context = StepContext { service, tamper };
    let prepared = match context.prepare(StepInput { request: &request, built }).await? {
        Prepared::Step(prepared) => prepared,
        Prepared::Build(spend) => return Ok(build(name, &spend)),
    };
    let step = sign_step(prepared.json, names);
    let planned = PlannedStep {
        step: step.clone(),
        expires: prepared.facts.last_valid_block_height.map(|block_height| Expiry { block_height }),
        signatures: Vec::new(),
    };

    names.iter().for_each(|packed| progress.step(packed).attempt = Attempt::Transaction(planned.clone()));

    Ok(sign(step))
}
