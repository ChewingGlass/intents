use super::{
    answer, done, flow::Steps, in_flight, plan_intent, plan_target, position, progress::Progress, record_signatures,
    sign, steps, Advance, Flight, Outcomes, StepList,
};
use super::{events, landed, stop};
use crate::{error::DOES_NOT_FIT, registry::IndexKey, Service, ServiceError};
use sdp_intents_compiler::IdRange;
use serde_json::Value;

pub(super) async fn advance(service: &Service, mut progress: Progress, call: Advance) -> Result<Value, ServiceError> {
    let steps = steps(service, &progress).await?;
    let names: Vec<String> = steps.names().into_iter().map(str::to_owned).collect();
    let recording: Vec<String> =
        names.iter().cloned().chain(names.iter().map(|name| stop::recovery_name(name))).collect();
    record_signatures(&mut progress, &recording, call.signatures);

    let outcomes = Outcomes::read(service, &progress).await?;
    landed::record(service, &mut progress, &outcomes, &recording).await?;
    let current = match position(&steps, &outcomes) {
        Some(last) => last.saturating_add(1),
        None => 0,
    };
    let stopped = progress.stopping || call.stop;

    if stopped {
        let at = stop::Stopping { steps: &steps, names: &names, current, outcomes: &outcomes };

        return stop::advance(service, progress, at, call.built, call.tamper).await;
    }

    let list = |progress: &Progress| StepList::new(progress, &names, current);

    let Some(name) = names.get(current) else {
        let next = completion(service, &steps, &mut progress, &outcomes).await?;

        return answer(&progress, &list(&progress), next);
    };

    match in_flight(service, &progress, name, &outcomes).await? {
        Flight::Pending(step) => return answer(&progress, &list(&progress), sign(step)),
        Flight::Landing(until) | Flight::Unknown(until) => return answer(&progress, &list(&progress), until),
        Flight::Gone => progress.clear_planned(name),
        Flight::Idle => {}
    }

    let step = StepRun { service, steps: &steps, current };
    let next = step.plan(&mut progress, &names, call.built, call.tamper).await?;

    answer(&progress, &list(&progress), next)
}

pub(super) async fn completion(
    service: &Service,
    steps: &Steps,
    progress: &mut Progress,
    outcomes: &Outcomes,
) -> Result<Value, ServiceError> {
    match steps {
        Steps::Flow(flow) if !flow.outcomes.is_empty() => {
            let last = steps.names().last().copied().unwrap_or_default();

            events::outcome(service, flow, progress, outcomes.latest(), last).await
        }
        Steps::Single | Steps::Flow(_) => Ok(done()),
    }
}

/// How many steps from `current` share one transaction: each step joins while its recipe is static
/// or a program, which the planner builds on the state that the earlier segments leave. A remote
/// endpoint or a shielded spend reads the chain without them.
pub(super) async fn pack_len(
    service: &Service,
    steps: &Steps,
    progress: &Progress,
    current: usize,
) -> Result<usize, ServiceError> {
    let Steps::Flow(flow) = steps else { return Ok(1) };
    let mut len = 0usize;

    for position in current..flow.steps.len() {
        if !builds_on_earlier(service, progress, position).await? {
            break;
        }

        len = len.saturating_add(1);
    }

    Ok(len.max(1))
}

pub(super) async fn builds_on_earlier(
    service: &Service,
    progress: &Progress,
    position: usize,
) -> Result<bool, ServiceError> {
    let exact = &progress.pins.steps.get(position).ok_or_else(super::versions::missing_pin)?.intent.implementation;
    let pinned = IdRange::parse(exact).map_err(ServiceError::invalid_request)?;
    let published =
        crate::resources::version(&service.chain, IndexKey::implementation(&pinned.id), pinned.lowest).await?;

    Ok(matches!(published.pointer("/document/recipe/kind").and_then(Value::as_str), Some("static" | "program")))
}

/// The steps that a pack would hold, from `current`.
struct PackStart<'n> {
    current: usize,
    names: &'n [String],
    len: usize,
}

/// The `sign` of the most steps from `current` that fit one transaction, down to one step.
async fn plan_pack(
    service: &Service,
    progress: &mut Progress,
    steps: &Steps,
    start: PackStart<'_>,
    tamper: bool,
) -> Result<Value, ServiceError> {
    for len in (1..=start.len).rev() {
        let names = start
            .names
            .get(start.current..start.current.saturating_add(len))
            .ok_or_else(|| ServiceError::refused("flow", "no such step"))?;
        let target = plan_target(steps, progress, start.current, names)?;

        match plan_intent(service, progress, target, None, tamper).await {
            Err(error) if error.code == DOES_NOT_FIT && len > 1 => continue,
            planned => return planned,
        }
    }

    Err(ServiceError::refused("flow", "no step to plan"))
}

struct StepRun<'a> {
    service: &'a Service,
    steps: &'a Steps,
    current: usize,
}

impl StepRun<'_> {
    async fn plan(
        &self,
        progress: &mut Progress,
        names: &[String],
        built: Option<super::Built>,
        tamper: bool,
    ) -> Result<Value, ServiceError> {
        let next = match pack_len(self.service, self.steps, progress, self.current).await? {
            1 => {
                let only = names
                    .get(self.current..=self.current)
                    .ok_or_else(|| ServiceError::refused("flow", "no such step"))?;
                let target = plan_target(self.steps, progress, self.current, only)?;

                plan_intent(self.service, progress, target, built, tamper).await?
            }
            len => {
                plan_pack(self.service, progress, self.steps, PackStart { current: self.current, names, len }, tamper)
                    .await?
            }
        };
        Ok(next)
    }
}
