use super::{
    check_after,
    flow::Steps,
    landing_wait,
    progress::{Progress, StepRecord},
    receipt, Flight, MatchedTransaction, Outcomes,
};
use crate::{Service, ServiceError};
use sdp_intents_chain::Confirmed;
use serde_json::json;
use std::collections::BTreeMap;

/// The signatures of the last `sign` belong to the first step that is planned and unsigned, and to
/// each step that its transaction packs.
pub(super) fn record_signatures(progress: &mut Progress, names: &[String], signatures: Vec<String>) {
    if signatures.is_empty() {
        return;
    }

    let unsigned = names.iter().find_map(|name| {
        let planned = progress.steps.get(name.as_str())?.planned()?;

        planned.signatures.is_empty().then(|| planned.step.clone())
    });
    let Some(step) = unsigned else { return };

    progress
        .steps
        .values_mut()
        .filter_map(StepRecord::planned_mut)
        .filter(|planned| planned.step == step)
        .for_each(|planned| planned.signatures = signatures.clone());
}

/// The last step whose planned transaction landed, scanning from the end.
pub(super) fn position(steps: &Steps, outcomes: &Outcomes) -> Option<usize> {
    steps.names().iter().rposition(|name| outcomes.of(name) == Some(true))
}

/// Confirmed transactions that match their planned operations.
impl Outcomes {
    pub(super) async fn read(service: &Service, progress: &Progress) -> Result<Self, ServiceError> {
        let attempts = progress
            .steps
            .iter()
            .filter_map(|(name, record)| {
                let plan = record.planned()?;
                let signature = plan.signatures.first()?;

                Some((name, plan, signature))
            })
            .map(|(name, plan, text)| {
                let signature = text
                    .parse::<solana_signature::Signature>()
                    .map_err(|_| ServiceError::invalid_request(format!("`{text}` is not a signature")))?;

                Ok((name, plan, signature))
            })
            .collect::<Result<Vec<_>, ServiceError>>()?;
        let signatures: Vec<_> = attempts.iter().map(|(_, _, signature)| *signature).collect();
        if signatures.is_empty() {
            return Ok(Self(BTreeMap::new()));
        }

        let statuses = service.chain.confirmed(&signatures).await?;
        let mut history = BTreeMap::new();
        let mut matched = BTreeMap::new();

        for ((name, plan, signature), status) in attempts.into_iter().zip(statuses) {
            let Some(status) = status else { continue };
            let text = signature.to_string();
            if !history.contains_key(&text) {
                history.insert(text.clone(), service.chain.landed_with_meta(&text).await?);
            }

            let Some(answer) = history.get(&text).and_then(Option::as_ref) else { continue };
            if answer.get("slot").and_then(serde_json::Value::as_u64) != Some(status.slot())
                || answer.pointer("/meta/err").map(serde_json::Value::is_null) != Some(status.succeeded())
            {
                continue;
            }

            if !receipt::matches(service, &plan.step, &signature, answer).await? {
                return Err(ServiceError::refused(
                    "signatureMismatch",
                    format!("the transaction for step `{name}` does not match its planned operation"),
                ));
            }

            matched.insert(name.clone(), MatchedTransaction { status, answer: answer.clone() });
        }

        Ok(Self(matched))
    }

    pub(super) fn matched(&self, name: &str) -> Option<&MatchedTransaction> {
        self.0.get(name)
    }

    /// Whether the step's transaction landed, failed, or is unknown to the cluster.
    pub(super) fn of(&self, name: &str) -> Option<bool> {
        self.matched(name).map(|receipt| receipt.status.succeeded())
    }

    /// The newest step whose transaction landed and succeeded, which an event condition searches
    /// after.
    pub(super) fn latest(&self) -> Option<&Confirmed> {
        self.0
            .values()
            .map(|receipt| &receipt.status)
            .filter(|status| status.succeeded())
            .max_by_key(|status| status.slot())
    }
}

/// The state of a step's planned transaction.
pub(super) async fn in_flight(
    service: &Service,
    progress: &Progress,
    name: &str,
    outcomes: &Outcomes,
) -> Result<Flight, ServiceError> {
    let Some(planned) = progress.steps.get(name).and_then(StepRecord::planned) else {
        return Ok(Flight::Idle);
    };
    if outcomes.of(name) == Some(false) {
        return Ok(Flight::Gone);
    }

    // A plan of instructions alone has no blockhash, so only the caller's signature tells whether
    // the transaction that it compiled landed.
    let Some(expires) = planned.expires else {
        return match planned.signatures.is_empty() {
            true => Err(ServiceError::refused(
                "signatureNeeded",
                format!("step `{name}` holds instructions that the caller compiled. Send the signature of that transaction."),
            )),
            false => Ok(Flight::Landing(json!({
                "kind": "wait",
                "step": name,
                "until": { "landed": planned.signatures },
                "message": format!("step `{name}` lands"),
                "checkAfter": check_after(),
            }))),
        };
    };

    let live = service.chain.block_height().await? <= expires.block_height;

    // Only the cluster's record of the signature proves that an expired step did not land.
    match (live, planned.signatures.is_empty()) {
        (true, true) => Ok(Flight::Pending(planned.step.clone())),
        (true, false) => Ok(Flight::Landing(landing_wait(name, planned, expires))),
        (false, false) => Ok(Flight::Unknown(json!({
            "kind": "wait",
            "step": name,
            "until": { "landed": planned.signatures },
            "message": format!("step `{name}` expired and its settlement is unknown"),
            "checkAfter": check_after(),
        }))),
        (false, true) => Err(ServiceError::refused(
            "signatureNeeded",
            format!(
                "step `{name}` expired, and without its signature the service cannot tell whether it landed. \
                 Send the signature, or start again."
            ),
        )),
    }
}
