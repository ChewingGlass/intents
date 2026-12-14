use super::progress::{Progress, VERSION};
use super::{advance, deprecation_warnings, pins, Advance, Built};
use crate::{
    requests::intents::{BuiltRequest, ContinueRequest},
    requests::plan::PlanRequest,
    Service, ServiceError,
};
use sdp_intents_client::remote;
use serde_json::Value;
use std::collections::BTreeMap;

/// With `tamper`, the first step's transaction differs from its plan, as `planning::prepare` says.
pub(crate) async fn start(service: &Service, request: PlanRequest, tamper: bool) -> Result<Value, ServiceError> {
    crate::planning::check_request(service, &request).await?;

    let unpinned = Progress {
        v: VERSION,
        request,
        pins: Default::default(),
        steps: BTreeMap::new(),
        stopping: false,
        stopped: None,
        searched: BTreeMap::new(),
        outcome: None,
    };
    let pinned = pins(service, &unpinned).await?;
    let warnings = deprecation_warnings(service, &pinned.documents).await?;

    let mut answered = advance(
        service,
        Progress { pins: pinned.versions, ..unpinned },
        Advance { signatures: Vec::new(), built: None, tamper, stop: false },
    )
    .await?;
    if let Some(answered) = answered.as_object_mut() {
        answered.insert("warnings".to_owned(), Value::from(warnings));
    }

    Ok(answered)
}

pub(crate) async fn resume(service: &Service, body: ContinueRequest, tamper: bool) -> Result<Value, ServiceError> {
    let ContinueRequest { progress, signatures, built, stop } = body;
    progress.validate()?;
    let built = match built {
        Some(built) => Some(Built::read(service, built).await?),
        None => None,
    };

    advance(service, progress, Advance { signatures, built, tamper, stop }).await
}

impl Built {
    pub(super) async fn read(service: &Service, built: BuiltRequest) -> Result<Self, ServiceError> {
        let answer = remote::read_answer(&serde_json::to_value(built.answer)?)?;
        let tables = crate::planning::lookup_tables(&service.chain, &answer.lookup_tables()).await?;

        Ok(Self { answer: answer.read(&tables)? })
    }
}
