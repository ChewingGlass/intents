use super::{
    build,
    flow::{Bindings, StepIntent, Steps},
    progress::{Attempt, Expiry, PlannedStep, Progress},
    sign, sign_step, Built, PlanTarget,
};
use crate::{
    planning::{Prepared, StepContext, StepInput},
    Service, ServiceError,
};
use serde_json::Value;

/// The steps from `position` that `names` name, as one plan request.
pub(super) fn plan_target<'n>(
    steps: &Steps,
    progress: &Progress,
    position: usize,
    names: &'n [String],
) -> Result<PlanTarget<'n>, ServiceError> {
    let position_byte =
        u8::try_from(position).map_err(|_| ServiceError::refused("flow", "a flow holds at most 127 steps"))?;
    let bindings = Bindings { progress };
    let (request, outer) = match steps {
        Steps::Single => (bindings.pinned_request()?, None),
        Steps::Flow(flow) => {
            let packed: Vec<&StepIntent> =
                flow.steps.iter().skip(position).take(names.len()).map(|step| &step.intent).collect();

            (bindings.steps_request(position, &packed, false)?, Some(bindings.pinned_request()?))
        }
    };

    Ok(PlanTarget { request, outer, position: position_byte, recovery: false, names })
}

/// The `sign` of a step or a recovery, or the `build` that the caller's wallet answers before it
/// can plan.
pub(super) async fn plan_intent(
    service: &Service,
    progress: &mut Progress,
    target: PlanTarget<'_>,
    built: Option<Built>,
    tamper: bool,
) -> Result<Value, ServiceError> {
    let PlanTarget { request, outer, position, recovery, names } = target;
    let name = names.first().map(String::as_str).unwrap_or_default();
    let flow = outer.as_ref().map(|request| crate::planning::FlowRequest { request, step: position, recovery });
    let built = built.map(|Built { answer }| answer);
    let context = StepContext { service, tamper };
    let prepared = match context.prepare(StepInput { request: &request, flow, built }).await? {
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
