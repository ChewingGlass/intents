//! `progress`: the record of a flow that the chain cannot show (`DESIGN.md`, 4.19). The caller stores
//! the latest one and sends it back unchanged.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ServiceError;

pub const VERSION: u8 = 3;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Progress {
    pub v: u8,
    pub request: crate::requests::plan::PlanRequest,
    pub pins: VersionPins,
    #[serde(default)]
    pub steps: BTreeMap<String, StepRecord>,
    /// The caller asked to stop the flow. It stops once no planned step can still land.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub stopping: bool,
    /// How many steps had landed when the flow stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<usize>,
    /// For each event condition, the newest signature that a search read and found nothing in, so
    /// that the next search stops there.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub searched: BTreeMap<String, String>,
    /// The outcome that ended the flow, once a search found it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VersionPins {
    pub request: Vec<IntentVersions>,
    pub steps: Vec<StepVersions>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IntentVersions {
    pub interface: String,
    pub implementation: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StepVersions {
    pub intent: IntentVersions,
    pub recovery: Option<IntentVersions>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StepRecord {
    #[serde(default)]
    pub attempt: Attempt,
    #[serde(skip)]
    pub landed: Option<crate::landed::LandedRecord>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "camelCase")]
pub enum Attempt {
    #[default]
    Empty,
    Transaction(PlannedStep),
}

impl StepRecord {
    pub fn planned(&self) -> Option<&PlannedStep> {
        match &self.attempt {
            Attempt::Transaction(planned) => Some(planned),
            Attempt::Empty => None,
        }
    }

    pub fn planned_mut(&mut self) -> Option<&mut PlannedStep> {
        match &mut self.attempt {
            Attempt::Transaction(planned) => Some(planned),
            Attempt::Empty => None,
        }
    }
}

/// A step's transaction until it lands or expires. `continue` returns the same step meanwhile, so
/// that a second signature signs the same bytes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedStep {
    pub step: Value,
    /// Absent for a plan of instructions alone, which the caller compiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<Expiry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signatures: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expiry {
    pub block_height: u64,
}

impl Progress {
    #[cfg(test)]
    pub fn read(value: Option<&Value>) -> Result<Self, ServiceError> {
        let value = value.ok_or_else(|| ServiceError::invalid_request("the body holds `progress`"))?;
        let progress: Self = serde_json::from_value(value.clone())
            .map_err(|error| ServiceError::invalid_request(format!("`progress` does not parse: {error}")))?;

        progress.validate()?;

        Ok(progress)
    }

    pub fn validate(&self) -> Result<(), ServiceError> {
        if self.v != VERSION {
            return Err(ServiceError::invalid_request(format!("`progress` is version {}, not {VERSION}", self.v)));
        }

        Ok(())
    }

    /// How many steps after `names[current]` its planned transaction packs.
    pub fn packed_after(&self, names: &[String], current: usize) -> usize {
        let planned = |name: &String| self.steps.get(name.as_str()).and_then(StepRecord::planned);
        let Some(first) = names.get(current).and_then(planned) else { return 0 };

        names
            .iter()
            .skip(current.saturating_add(1))
            .take_while(|name| planned(name).is_some_and(|other| other.step == first.step))
            .count()
    }

    /// Forgets the step's planned transaction, for each step that it packs.
    pub fn clear_planned(&mut self, name: &str) {
        let Some(step) = self.steps.get(name).and_then(StepRecord::planned).map(|planned| planned.step.clone()) else {
            return;
        };

        self.steps
            .values_mut()
            .filter(|record| record.planned().is_some_and(|planned| planned.step == step))
            .for_each(|record| record.attempt = Attempt::Empty);
    }

    pub fn step(&mut self, name: &str) -> &mut StepRecord {
        self.steps.entry(name.to_owned()).or_default()
    }

    pub fn json(&self) -> Result<Value, ServiceError> {
        serde_json::to_value(self).map_err(ServiceError::from)
    }
}
