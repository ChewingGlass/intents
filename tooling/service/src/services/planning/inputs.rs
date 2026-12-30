use std::num::NonZeroU64;

use intents_compiler::CompiledPlan;
use intents_planner::{Estimates, IntentDocuments, Payers, PlanRequest};

use crate::kora::SignaturePrice;

pub(super) struct PlannerInputs<'a, 'c> {
    pub compiled: &'a CompiledPlan<'c>,
    /// The stored `execute`s of each intent, in the order of the intents.
    pub stored: &'a [Vec<Vec<u8>>],
    pub display_names: &'a [intents_planner::Name],
    pub terms: PlanTerms,
    pub relay_fee: Option<NonZeroU64>,
    pub estimates: Estimates,
}

/// What a signed text states beside its intents. `expires_at` is the Clock time after which the
/// plan cannot land, so every step of one text expires together.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PlanTerms {
    pub expires_at: Option<u64>,
    pub principal: Option<intents_spec::Address>,
    /// The account that the person signs as, which replaces the request's `reviewer`. A Vector
    /// wallet names its system wallet, whose own labels the registry prints.
    pub reviewer: Option<intents_spec::Address>,
    pub issued_at: u64,
    /// The plan pays this price for each signature of its message.
    pub relay_price: Option<SignaturePrice>,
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
                chained: &intent.chained,
                nested: self.stored.get(index).map(Vec::as_slice).unwrap_or_default(),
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
            reviewer: self.terms.reviewer.or(self.compiled.reviewer),
            issued_at: self.terms.issued_at,
            relay_fee: self.relay_fee,
            estimates: &self.estimates,
        }
    }
}
