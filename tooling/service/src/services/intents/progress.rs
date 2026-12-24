//! `progress`: the record of a request that the chain cannot show. The caller stores the latest one
//! and sends it back unchanged.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ServiceError;

pub const VERSION: u8 = 4;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Progress {
    pub v: u8,
    pub request: crate::requests::plan::PlanRequest,
    pub pins: VersionPins,
    #[serde(default)]
    pub steps: BTreeMap<String, StepRecord>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VersionPins {
    pub request: Vec<IntentVersions>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IntentVersions {
    pub interface: String,
    pub implementation: String,
}

/// A step, and its planned transaction until it lands or expires.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StepRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned: Option<PlannedStep>,
    #[serde(skip)]
    pub landed: Option<crate::landed::LandedRecord>,
}

impl StepRecord {
    pub fn planned(&self) -> Option<&PlannedStep> {
        self.planned.as_ref()
    }

    pub fn planned_mut(&mut self) -> Option<&mut PlannedStep> {
        self.planned.as_mut()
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

    /// Forgets the step's planned transaction, for each step that it packs.
    pub fn clear_planned(&mut self, name: &str) {
        let Some(step) = self.steps.get(name).and_then(StepRecord::planned).map(|planned| planned.step.clone()) else {
            return;
        };

        self.steps
            .values_mut()
            .filter(|record| record.planned().is_some_and(|planned| planned.step == step))
            .for_each(|record| record.planned = None);
    }

    pub fn step(&mut self, name: &str) -> &mut StepRecord {
        self.steps.entry(name.to_owned()).or_default()
    }

    pub fn json(&self) -> Result<Value, ServiceError> {
        serde_json::to_value(self).map_err(ServiceError::from)
    }
}
