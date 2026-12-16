use intents_compiler::{Catalog, CompiledPlan};
use intents_planner::{IntentDocuments, Payers, PlanRequest, Witness};
use serde_json::Value;

use crate::{nested::CompiledWitness, ServiceError};

pub(super) struct Evidence {
    compiled: Vec<Vec<CompiledWitness>>,
}

impl Evidence {
    pub fn compile(catalog: &Catalog, witnesses: &[Vec<Value>]) -> Result<Self, ServiceError> {
        let compiled = witnesses
            .iter()
            .map(|witnesses| crate::nested::compile_witnesses(catalog, witnesses))
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self { compiled })
    }

    pub fn witnesses(&self) -> Vec<Vec<Witness<'_>>> {
        self.compiled.iter().map(|witnesses| witnesses.iter().map(CompiledWitness::as_witness).collect()).collect()
    }
}

pub(super) struct PlannerInputs<'a, 'c> {
    pub compiled: &'a CompiledPlan<'c>,
    pub witnesses: &'a [Vec<Witness<'a>>],
    pub display_names: &'a [intents_planner::Name],
    pub expires_at: Option<u64>,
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
                witnesses: self.witnesses.get(index).map(Vec::as_slice).unwrap_or_default(),
            })
            .collect();

        PlanRequest {
            intents,
            payers: Payers { fee: &self.compiled.payers.fee, rent: &self.compiled.payers.rent },
            priority_fee_lamports: self.compiled.priority_fee_lamports,
            valid_for_seconds: self.compiled.valid_for_seconds,
            expires_at: self.expires_at,
            labels: self.compiled.labels,
            display_names: self.display_names,
        }
    }
}
