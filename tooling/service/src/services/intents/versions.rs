use super::{
    progress::{IntentVersions, Progress, VersionPins},
    IndexKind, Pin,
};
use crate::ErrorCode;
use crate::{
    registry::{pick, IndexKey, Registry},
    Service, ServiceError,
};
use intents_compiler::IdRange;
use intents_planner::VersionAge;

/// The exact version of each interface and implementation that the request names, so that a new
/// version cannot change a request that has started.
pub(super) async fn pins(service: &Service, progress: &Progress) -> Result<Pinned, ServiceError> {
    let ranges = progress
        .request
        .intents
        .iter()
        .flat_map(|intent| VersionRange::of(&intent.interface, intent.implementation.as_deref()))
        .collect::<Result<Vec<_>, _>>()?;
    let request_pins = exact_all(service, &ranges).await?;
    let request_versions = request_pins.as_chunks::<2>().0.iter().map(exact_pair).collect();
    let versions = VersionPins { request: request_versions };

    Ok(Pinned { versions, documents: request_pins })
}

pub(super) struct Pinned {
    pub versions: VersionPins,
    pub documents: Vec<Pin>,
}

pub(super) fn missing_pin() -> ServiceError {
    ServiceError::refused(ErrorCode::VersionPin, "an intent has no exact interface and implementation pair")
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
        let entry = pick(&view, &self.range, VersionAge::NONE)?.entry;
        let id = format!("{}@{}", self.range.id, entry.version);

        Ok(Pin { id, deprecation: view.deprecation() })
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
