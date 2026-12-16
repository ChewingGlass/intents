use super::landed;
use super::{
    answer, done, in_flight, plan_intent, plan_target, progress::Progress, record_signatures, sign, Advance, Flight,
    Outcomes, StepList, ONLY_STEP,
};
use crate::{Service, ServiceError};
use serde_json::Value;

pub(super) async fn advance(service: &Service, mut progress: Progress, call: Advance) -> Result<Value, ServiceError> {
    let names = [ONLY_STEP.to_owned()];
    record_signatures(&mut progress, &names, call.signatures);

    let outcomes = Outcomes::read(service, &progress).await?;
    landed::record(service, &mut progress, &outcomes, &names).await?;
    let landed = outcomes.of(ONLY_STEP) == Some(true);
    let current = usize::from(landed);
    let list = |progress: &Progress| StepList::new(progress, &names, current);

    if landed {
        return answer(&progress, &list(&progress), done());
    }

    match in_flight(service, &progress, ONLY_STEP, &outcomes).await? {
        Flight::Pending(step) => return answer(&progress, &list(&progress), sign(step)),
        Flight::Landing(until) | Flight::Unknown(until) => return answer(&progress, &list(&progress), until),
        Flight::Gone => progress.clear_planned(ONLY_STEP),
        Flight::Idle => {}
    }

    let target = plan_target(&progress, &names)?;
    let next = plan_intent(service, &mut progress, target, call.built, call.tamper).await?;

    answer(&progress, &list(&progress), next)
}
