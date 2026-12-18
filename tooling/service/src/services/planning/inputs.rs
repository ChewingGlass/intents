use intents_compiler::{Catalog, CompiledPlan};
use intents_planner::{IntentDocuments, OutputIntent, Payers, PlanRequest};
use serde_json::Value;

use crate::{nested::CompiledOutputIntent, ServiceError};

pub(super) struct Evidence {
    compiled: Vec<Vec<CompiledOutputIntent>>,
}

impl Evidence {
    pub fn compile(catalog: &Catalog, output_intents: &[Vec<Value>]) -> Result<Self, ServiceError> {
        let compiled = output_intents
            .iter()
            .map(|output_intents| crate::nested::compile_output_intents(catalog, output_intents))
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self { compiled })
    }

    pub fn output_intents(&self) -> Vec<Vec<OutputIntent<'_>>> {
        self.compiled
            .iter()
            .map(|output_intents| output_intents.iter().map(CompiledOutputIntent::as_output_intent).collect())
            .collect()
    }
}

pub(super) struct PlannerInputs<'a, 'c> {
    pub compiled: &'a CompiledPlan<'c>,
    pub output_intents: &'a [Vec<OutputIntent<'a>>],
    pub display_names: &'a [intents_planner::Name],
    pub terms: PlanTerms,
}

/// What a signed text states beside its intents. `expires_at` is the Clock time after which the
/// plan cannot land, so every step of one text expires together.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PlanTerms {
    pub expires_at: Option<u64>,
    pub principal: Option<intents_spec::Address>,
    pub issued_at: u64,
    pub relay_fee: Option<core::num::NonZeroU64>,
}

impl<'a> PlannerInputs<'a, '_> {
    pub fn request(&'a self) -> PlanRequest<'a> {
        let intents = self
            .compiled
            .intents
            .iter()
            .enumerate()
            .map(|(index, intent)| IntentDocuments {
                interface: &intent.interface.bytes,
                implementation: &intent.implementation.bytes,
                intent: &intent.bytes,
                output_intents: self.output_intents.get(index).map(Vec::as_slice).unwrap_or_default(),
            })
            .collect();

        PlanRequest {
            intents,
            payers: Payers { fee: &self.compiled.payers.fee, rent: &self.compiled.payers.rent },
            priority_fee_lamports: self.compiled.priority_fee_lamports,
            valid_for_seconds: self.compiled.valid_for_seconds,
            expires_at: self.terms.expires_at,
            labels: self.compiled.labels,
            display_names: self.display_names,
            delivery: self.compiled.delivery,
            principal: self.terms.principal,
            issued_at: self.terms.issued_at,
            relay_fee: self.terms.relay_fee,
        }
    }
}
