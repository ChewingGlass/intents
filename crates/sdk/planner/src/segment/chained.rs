//! Inputs that read a measured output of an earlier segment. The signed intent states zero for one.
//! The planner measures the output in the simulation of the earlier segment, as `execute` does, and
//! plans the segment at that estimate. No signed byte and no text holds the estimate.

use intents_engine::{EngineError, MeasuredBy, MeasuredField, Recipe};
use intents_guards::{GuardedAccount, HoldingBefore};
use intents_render::{printable, ChainedText};
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::wire::{AppliesChecks, MeasuredOutputs};
use intents_spec::{Address, Applies, Index, InputRef, Intent};

use crate::plan::{ChainedAmount, ChainedMeasurement, MeasuredOutputMint};
use crate::verify::{guarded, Snapshot};
use crate::PlanError;

use super::{Checking, SegmentPlanner};

/// The value of a measured output that a later segment reads, in the simulation of its segment.
#[derive(Clone, Debug)]
pub(crate) struct MeasuredEstimate {
    pub(crate) output: Index<MeasuredOutputs>,
    name: String,
    mint: Option<Address>,
    value: u128,
    measurement: ChainedMeasurement,
}

impl MeasuredEstimate {
    /// `execute` refuses an increase of zero. A field can be zero.
    fn readable(&self) -> bool {
        match self.measurement {
            ChainedMeasurement::Increase => self.value > 0,
            ChainedMeasurement::Field => true,
        }
    }
}

impl SegmentPlanner<'_> {
    /// Binds the recipe again with each chained input at what its source added.
    pub(super) fn estimate(&mut self, measured: &[Vec<MeasuredEstimate>]) -> Result<(), PlanError> {
        let documents = self.documents;
        let intent = Intent::parse(documents.intent)?;
        let chained = documents.chained.iter().map(|reference| self.chained_amount(*reference, measured));
        let chained = chained.collect::<Result<Vec<_>, _>>()?;
        let mut estimated = documents.intent.to_vec();

        for amount in &chained {
            let range = intent.input_range(amount.reference.input.into())?;
            let value = amount.estimate.to_le_bytes();
            let unfit = PlanError::ChainedSource(amount.reference.input.into());
            let stated = estimated.get_mut(range).ok_or(unfit.clone())?;
            let value = value.get(..stated.len()).filter(|_| fits(amount.estimate, stated.len())).ok_or(unfit)?;
            stated.copy_from_slice(value);
        }

        let estimated = self.estimates.keep(estimated);
        let payers = self.recipe.payers();
        let recipe = Recipe::parse(documents.interface, documents.implementation, estimated, payers);

        self.recipe = recipe.map_err(|error| self.below_minimum(error, &chained))?;
        self.chained = chained;

        Ok(())
    }

    fn chained_amount(
        &self,
        reference: ChainedInputV1,
        measured: &[Vec<MeasuredEstimate>],
    ) -> Result<ChainedAmount, PlanError> {
        let earlier = measured.get(usize::from(reference.step)).into_iter().flatten();
        let mut readable = earlier.filter(|measured| measured.output == reference.output && measured.readable());
        let source = readable.next().ok_or(PlanError::ChainedSource(reference.input.into()))?;
        let interface = self.recipe.interface();
        let input = interface.inputs()?.get(usize::from(reference.input)).ok_or(intents_spec::SpecError::BadIndex)?;
        let spends = self.recipe.conditions_limited_by(reference.input, &[])?.next().is_some();

        Ok(ChainedAmount {
            reference,
            input: printable(interface.text(input.name)?)?.to_owned(),
            output: source.name.clone(),
            mint: source.mint,
            estimate: source.value,
            measurement: source.measurement,
            spends,
        })
    }

    /// Names the minimum that an estimate does not reach. `execute` would refuse the step at that
    /// amount, after the person signs.
    fn below_minimum(&self, error: EngineError, chained: &[ChainedAmount]) -> PlanError {
        let EngineError::AppliesFailed { applies } = error else { return error.into() };
        let Some((input, minimum)) = self.minimum(applies) else { return error.into() };

        match chained.iter().find(|amount| InputRef::Interface(amount.reference.input) == input) {
            Some(ChainedAmount { input, estimate, .. }) => {
                PlanError::ChainedBelowMinimum { input: input.clone(), estimate: *estimate, minimum }
            }
            None => error.into(),
        }
    }

    fn minimum(&self, applies: Index<AppliesChecks>) -> Option<(InputRef, u64)> {
        let checks = self.recipe.implementation().applies_checks().ok()?;

        match checks.get(usize::from(applies))?.applies().ok()? {
            Applies::InputAtLeast { input, bound, .. } => Some((input, bound.get())),
            Applies::Owner { .. }
            | Applies::InputPresent { .. }
            | Applies::InputAbsent { .. }
            | Applies::InputEquals { .. }
            | Applies::InputNotEquals { .. }
            | Applies::HasExtension { .. }
            | Applies::LacksExtension { .. } => None,
        }
    }

    pub(super) fn chained_texts(&self) -> Vec<ChainedText<'_>> {
        self.chained.iter().map(ChainedAmount::text).collect()
    }

    /// The value of each output that a later segment reads. `execute` measures after the network fee
    /// and after the top-up of the result account, so neither counts.
    pub(super) fn measured_estimates(
        &self,
        checking: &Checking,
        snapshots: &[Snapshot],
        fee: u64,
    ) -> Result<Vec<MeasuredEstimate>, PlanError> {
        let payers = self.recipe.payers();
        let top_up = checking.result.map_or(0, |result| result.lamports);
        let less_top_up = |account: GuardedAccount<'_>| match account.address == payers.rent {
            true => account.lamports.saturating_sub(top_up),
            false => account.lamports,
        };
        let without_fee = |account: GuardedAccount<'_>| match account.address == payers.fee {
            true => account.lamports.saturating_add(fee),
            false => account.lamports,
        };
        let before: Vec<GuardedAccount<'_>> = snapshots
            .iter()
            .map(|snapshot| guarded(&snapshot.address, &snapshot.before))
            .map(|account| GuardedAccount { lamports: less_top_up(account), ..account })
            .collect();
        let after: Vec<GuardedAccount<'_>> = snapshots
            .iter()
            .map(|snapshot| guarded(&snapshot.address, &snapshot.after))
            .map(|account| GuardedAccount { lamports: without_fee(account), ..account })
            .collect();

        self.read_outputs.iter().map(|output| self.measured_estimate(checking, *output, &before, &after)).collect()
    }

    /// The mint of each measured output that adds to a holding. An output whose holding does not
    /// resolve is left out, because nothing checks this list.
    pub(super) fn measured_mints(&self, outputs: &[u8]) -> Result<Vec<MeasuredOutputMint>, PlanError> {
        let declared = self.recipe.interface().measured_outputs()?.iter().zip(0u8..);
        let sources =
            declared.filter_map(|(_, index)| self.recipe.measured_source(outputs, Index::new(index)).ok().flatten());

        sources
            .filter_map(|source| match source.by {
                MeasuredBy::Increase(holding) => Some((source.name, holding.mint)),
                MeasuredBy::Field(_) => None,
            })
            .map(|(name, mint)| Ok(MeasuredOutputMint { output: printable(name)?.to_owned(), mint }))
            .collect()
    }

    fn measured_estimate(
        &self,
        checking: &Checking,
        output: Index<MeasuredOutputs>,
        before: &[GuardedAccount<'_>],
        after: &[GuardedAccount<'_>],
    ) -> Result<MeasuredEstimate, PlanError> {
        let outputs = &checking.built.outputs;
        let source = self.recipe.measured_source(outputs, output)?;
        let source = source.ok_or(PlanError::NoMeasuredIncrease(output.into()))?;
        let name = printable(source.name)?.to_owned();

        let estimate = match source.by {
            MeasuredBy::Increase(holding) => {
                let kinds = self.recipe.account_kinds()?.collect::<Result<Vec<_>, _>>()?;
                let held = HoldingBefore::of(holding.owner, holding.mint, before, &kinds);
                let amount = held.and_then(|held| held.received(after)).map_err(PlanError::Guard)?;

                MeasuredEstimate {
                    output,
                    name,
                    mint: Some(holding.mint),
                    value: u128::from(amount),
                    measurement: ChainedMeasurement::Increase,
                }
            }
            MeasuredBy::Field(field) => MeasuredEstimate {
                output,
                name,
                mint: self.recipe.measured_output_mint(outputs, output)?,
                value: field_value(&field, after)?,
                measurement: ChainedMeasurement::Field,
            },
        };

        Ok(estimate)
    }
}

/// The field in the simulation, from the accounts that the segment can change, as `execute` reads it.
fn field_value(field: &MeasuredField, after: &[GuardedAccount<'_>]) -> Result<u128, PlanError> {
    let account = after.iter().find(|account| *account.address == field.address);
    let account = account.ok_or(PlanError::Engine(EngineError::MissingData { account: field.account }))?;

    Ok(field.value(account.data, account.owner)?)
}

/// Whether `value` fits in `width` bytes.
fn fits(value: u128, width: usize) -> bool {
    value.to_le_bytes().iter().skip(width).all(|byte| *byte == 0)
}
