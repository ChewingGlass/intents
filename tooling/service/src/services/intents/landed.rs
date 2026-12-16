//! The outputs of confirmed transactions that match their planned steps (`DESIGN.md`, 4.1).
//! The service derives each receipt from confirmed history on continuation.

use serde_json::{json, Map, Value};

use super::progress::{Progress, StepRecord};
use super::Outcomes;
use crate::error::ServiceError;
use crate::landed::{landed_from_answer, LandedRecord};
use crate::Service;

/// Steps in the same transaction share its receipt. Each gets the outputs of its own intent.
pub(super) async fn record(
    service: &Service,
    progress: &mut Progress,
    outcomes: &Outcomes,
    names: &[String],
) -> Result<(), ServiceError> {
    let mut recorded = std::collections::BTreeSet::new();
    for name in names {
        if recorded.contains(name) {
            continue;
        }

        let Some(record) = progress.steps.get(name) else { continue };
        let Some(planned) = record.planned() else { continue };
        if outcomes.of(name) != Some(true) || planned.step.get("intents").is_none() {
            continue;
        }

        let Some(receipt) = outcomes.matched(name) else { continue };
        let step = planned.step.clone();
        let packed: Vec<String> = names
            .iter()
            .filter(|other| {
                outcomes.matched(other).is_some_and(|matched| matched.status.signature() == receipt.status.signature())
                    && progress
                        .steps
                        .get(other.as_str())
                        .and_then(StepRecord::planned)
                        .is_some_and(|other| other.step == step)
            })
            .cloned()
            .collect();
        let read = landed_from_answer(service, &step, &receipt.answer).await?;
        let own = read.intents.len() == packed.len();

        for (position, packed_name) in packed.iter().enumerate() {
            let intents = match own {
                true => read.intents.get(position).cloned().into_iter().collect(),
                false => read.intents.clone(),
            };

            progress.step(packed_name).landed = Some(LandedRecord { intents, ..read.clone() });
            recorded.insert(packed_name.clone());
        }
    }

    Ok(())
}

/// `{ "<step>": { "status": "landed", "slot", "intents" } }` for each step whose transaction landed:
/// `notFoundYet` marks a submitted earlier step when its receipt is unavailable.
pub(super) fn json(progress: &Progress, names: &[String], current: usize) -> Value {
    let entries: Map<String, Value> = names
        .iter()
        .enumerate()
        .filter_map(|(position, name)| {
            let record = progress.steps.get(name)?;
            let sent = record.planned().is_some_and(|planned| !planned.signatures.is_empty());
            let entry = match &record.landed {
                Some(landed) => {
                    json!({ "status": "landed", "slot": landed.slot.to_string(), "intents": landed.intents })
                }
                None if sent && position < current => json!({ "status": "notFoundYet" }),
                None => return None,
            };

            Some((name.clone(), entry))
        })
        .collect();

    Value::Object(entries)
}
