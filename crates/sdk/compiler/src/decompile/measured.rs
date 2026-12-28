//! An implementation's measurements, as `implementation/measured.rs` reads them.

use intents_spec::{Measurement, MeasurementV1};
use serde_json::{Map, Value};

use super::implementation::Document;
use super::json::{object, sparse_object};
use super::DecompileError;

impl Document<'_, '_> {
    /// `{ "<measured output>": <measurement> }`, or `None` with no measurements.
    pub(super) fn measured_outputs(&self) -> Result<Option<Value>, DecompileError> {
        let measurements = self.measurements(self.view.implementation_measured_outputs()?)?;

        Ok((!measurements.is_empty()).then_some(Value::Object(measurements)))
    }

    /// `{ "<measured output>": <measurement> }`, of a measurement table.
    pub(super) fn measurements(&self, measurements: &[MeasurementV1]) -> Result<Map<String, Value>, DecompileError> {
        measurements
            .iter()
            .map(|measurement| {
                let name = self
                    .names
                    .measured_outputs
                    .get(usize::from(measurement.output))
                    .ok_or(DecompileError::Spec(intents_spec::SpecError::BadIndex))?;

                Ok((name.clone(), self.measurement(measurement.source()?)?))
            })
            .collect()
    }

    fn measurement(&self, source: Measurement) -> Result<Value, DecompileError> {
        let (owner, mint, direction) = match source {
            Measurement::Increase { owner, mint, .. } => (owner, mint, None),
            Measurement::Decrease { owner, mint, .. } => (owner, mint, Some("decrease")),
            Measurement::Field { account, owner, offset, .. } => {
                return Ok(object([(
                    "field",
                    object([
                        ("account", Value::from(self.names.account_reference(account)?)),
                        ("owner", Value::from(self.names.address(owner)?)),
                        ("offset", Value::from(offset.get().to_string())),
                    ]),
                )]))
            }
        };

        Ok(object([(
            "delta",
            sparse_object([
                ("owner", Some(Value::from(self.names.value(owner)?))),
                ("mint", Some(Value::from(self.names.value(mint)?))),
                ("direction", direction.map(Value::from)),
            ]),
        )]))
    }
}
