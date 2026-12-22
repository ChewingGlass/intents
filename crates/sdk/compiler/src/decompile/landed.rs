//! An implementation's landed bindings, as `implementation/landed.rs` reads them.

use intents_spec::{LandedSource, LandedV1};
use serde_json::{Map, Value};

use super::implementation::Document;
use super::json::{object, sparse_object};
use super::DecompileError;

impl Document<'_, '_> {
    /// `{ "<landed output>": <binding> }`, or `None` with no bindings.
    pub(super) fn landed(&self) -> Result<Option<Value>, DecompileError> {
        let bindings = self.bindings(self.view.landed()?)?;

        Ok((!bindings.is_empty()).then_some(Value::Object(bindings)))
    }

    /// `{ "<landed output>": <binding> }`, of a landed table.
    pub(super) fn bindings(&self, bindings: &[LandedV1]) -> Result<Map<String, Value>, DecompileError> {
        bindings
            .iter()
            .map(|binding| {
                let name = self
                    .names
                    .landed
                    .get(usize::from(binding.output))
                    .ok_or(DecompileError::Spec(intents_spec::SpecError::BadIndex))?;

                Ok((name.clone(), self.binding(binding.source()?)?))
            })
            .collect()
    }

    fn binding(&self, source: LandedSource) -> Result<Value, DecompileError> {
        let (owner, mint, direction) = match source {
            LandedSource::Increase { owner, mint, .. } => (owner, mint, None),
            LandedSource::Decrease { owner, mint, .. } => (owner, mint, Some("decrease")),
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
