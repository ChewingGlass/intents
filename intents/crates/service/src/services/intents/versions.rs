use super::{
    flow::{Flow, FlowStep, Steps},
    guarantees,
    progress::{IntentVersions, Progress, StepVersions, VersionPins},
    IndexKind, Pin,
};
use crate::{
    registry::{pick, IndexKey, Registry},
    Service, ServiceError,
};
use base64::Engine as _;
use sdp_intents_compiler::IdRange;
use serde_json::Value;

/// The request's steps. A request of one intent whose implementation is a flow has the flow's steps.
pub(super) async fn steps(service: &Service, progress: &Progress) -> Result<Steps, ServiceError> {
    let [intent] = progress.pins.request.as_slice() else {
        return Ok(Steps::Single);
    };
    let exact = &intent.implementation;

    let intent = progress.request.intents.first().ok_or_else(missing_pin)?;
    let pinned = check_exact(intent.implementation.as_deref().ok_or_else(missing_pin)?, exact)?;
    let published =
        crate::resources::version(&service.chain, IndexKey::implementation(&pinned.id), pinned.lowest).await?;

    match published.pointer("/document/recipe/kind").and_then(Value::as_str) {
        Some("flow") => {
            let listed = published.pointer("/document/recipe/steps").cloned().unwrap_or_default();
            let steps: Vec<FlowStep> = serde_json::from_value(listed)
                .map_err(|error| ServiceError::refused("flow", format!("the flow's steps do not read: {error}")))?;
            let object =
                |pointer: &str| published.pointer(pointer).and_then(Value::as_object).cloned().unwrap_or_default();
            let bytes = published
                .get("bytes")
                .and_then(Value::as_str)
                .and_then(|text| base64::engine::general_purpose::STANDARD.decode(text).ok())
                .ok_or_else(|| ServiceError::refused("flow", "the flow's document is not base64"))?;

            Ok(Steps::Flow(Flow {
                steps,
                outcomes: object("/document/recipe/outcomes"),
                events: object("/document/events"),
                bytes,
            }))
        }
        _ => Ok(Steps::Single),
    }
}

/// The exact version of each interface and implementation that the request and its flow name, so
/// that a new version cannot change a flow that has started.
pub(super) async fn pins(service: &Service, progress: &Progress) -> Result<Pinned, ServiceError> {
    let ranges = progress
        .request
        .intents
        .iter()
        .flat_map(|intent| VersionRange::of(&intent.interface, intent.implementation.as_deref()))
        .collect::<Result<Vec<_>, _>>()?;
    let request_pins = exact_all(service, &ranges).await?;
    let request_versions = request_pins.as_chunks::<2>().0.iter().map(exact_pair).collect();
    let versions = VersionPins { request: request_versions, steps: Vec::new() };
    let pinned = Progress { pins: versions.clone(), ..progress.clone() };
    let Steps::Flow(flow) = steps(service, &pinned).await? else {
        return Ok(Pinned { versions, documents: request_pins });
    };

    let step_ranges = flow
        .steps
        .iter()
        .flat_map(|step| [Some(&step.intent), step.recover.as_ref()])
        .flatten()
        .flat_map(|intent| VersionRange::of(&intent.interface, intent.implementation.as_deref()))
        .collect::<Result<Vec<_>, _>>()?;
    let step_pins = exact_all(service, &step_ranges).await?;
    check_step_tiers(&request_pins, &step_pins)?;

    let mut pairs = step_pins.as_chunks::<2>().0.iter().map(exact_pair);
    let mut next = || pairs.next().ok_or_else(missing_pin);
    let steps = flow
        .steps
        .iter()
        .map(|step| Ok(StepVersions { intent: next()?, recovery: step.recover.as_ref().map(|_| next()).transpose()? }))
        .collect::<Result<Vec<_>, ServiceError>>()?;
    let versions = VersionPins { steps, ..versions };
    guarantees::check_pinned(service, &versions).await?;

    Ok(Pinned { versions, documents: request_pins.into_iter().chain(step_pins).collect() })
}

pub(super) struct Pinned {
    pub versions: VersionPins,
    pub documents: Vec<Pin>,
}

pub(super) fn missing_pin() -> ServiceError {
    ServiceError::refused("flow", "an intent has no exact interface and implementation pair")
}

pub(super) fn check_exact(requested: &str, exact: &str) -> Result<IdRange, ServiceError> {
    let range = IdRange::parse(requested).map_err(ServiceError::invalid_request)?;
    let pinned = IdRange::parse(exact).map_err(ServiceError::invalid_request)?;

    if !pinned.exact || pinned.id != range.id || !range.covers(pinned.lowest) {
        return Err(missing_pin());
    }

    Ok(pinned)
}

fn exact_pair([interface, implementation]: &[Pin; 2]) -> IntentVersions {
    IntentVersions { interface: interface.id.clone(), implementation: implementation.id.clone() }
}

/// One warning for each deprecated document that the request pins, with its replacement.
pub(super) async fn deprecation_warnings(service: &Service, pins: &[Pin]) -> Result<Vec<String>, ServiceError> {
    let replacements: Vec<_> = pins.iter().filter_map(|pin| pin.deprecation?.replaced_by).collect();
    let ids = crate::resources::index_ids(&service.chain, &replacements).await?;

    Ok(pins
        .iter()
        .filter(|pin| pin.deprecation.is_some())
        .map(|pin| {
            let deprecation = crate::resources::deprecation_json(pin.deprecation, &ids);

            crate::resources::deprecation_warning(&pin.id, &deprecation)
        })
        .collect())
}

/// A flow's index entry holds the worst tier of its steps when it was published. A step version
/// published later above that tier is refused, so the interface's approval keeps its meaning.
pub(super) fn check_step_tiers(request_pins: &[Pin], step_pins: &[Pin]) -> Result<(), ServiceError> {
    let flow = request_pins
        .iter()
        .find(|pin| pin.kind == IndexKind::Implementation)
        .ok_or_else(|| ServiceError::refused("flow", "the flow request names no implementation"))?;
    let above = step_pins.iter().find(|pin| pin.kind == IndexKind::Implementation && pin.tier > flow.tier);

    match above {
        Some(step) => Err(ServiceError::refused(
            "stepTier",
            format!("{} is tier {}, above the tier {} of the flow {}", step.id, step.tier, flow.tier, flow.id),
        )),
        None => Ok(()),
    }
}

struct VersionRange {
    kind: IndexKind,
    text: String,
}

impl VersionRange {
    fn of(interface: &str, implementation: Option<&str>) -> [Result<Self, ServiceError>; 2] {
        let interface = Ok(Self { kind: IndexKind::Interface, text: interface.to_owned() });
        let implementation = implementation
            .map(|text| Self { kind: IndexKind::Implementation, text: text.to_owned() })
            .ok_or_else(missing_pin);

        [interface, implementation]
    }

    fn parse(&self) -> Result<ParsedRange, ServiceError> {
        Ok(ParsedRange { kind: self.kind, range: IdRange::parse(&self.text).map_err(ServiceError::invalid_request)? })
    }
}

struct ParsedRange {
    kind: IndexKind,
    range: IdRange,
}

impl ParsedRange {
    fn key(&self) -> IndexKey {
        match self.kind {
            IndexKind::Interface => IndexKey::interface(&self.range.id),
            IndexKind::Implementation => IndexKey::implementation(&self.range.id),
        }
    }

    fn pin(&self, index: crate::registry::IndexAccount) -> Result<Pin, ServiceError> {
        let view = index.view()?;
        let entry = pick(&view, &self.range)?;
        let id = format!("{}@{}", self.range.id, entry.version);

        Ok(Pin { kind: self.kind, id, tier: entry.tier, deprecation: view.deprecation() })
    }
}

async fn exact_all(service: &Service, ranges: &[VersionRange]) -> Result<Vec<Pin>, ServiceError> {
    let parsed = ranges.iter().map(VersionRange::parse).collect::<Result<Vec<_>, _>>()?;
    let keys = parsed.iter().map(ParsedRange::key).collect();
    let indexes = Registry { chain: &service.chain }.indexes(keys).await?;
    if indexes.len() != parsed.len() {
        return Err(missing_pin());
    }

    parsed.into_iter().zip(indexes).map(|(range, index)| range.pin(index)).collect()
}
