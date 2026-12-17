//! The checks of what the client-hint tables hold: suggestions, keywords, input sources and reads,
//! the rank rule, output intent sources, intent checks and landed outputs. No program reads a hint, so
//! `publish` skips these checks, and every offchain reader runs them through [`Interface::parse`].
//! A document whose hints fail them still publishes, and no client can use it.

use super::entries::{InputV1, LandedOutputV1};
use super::rank::{bound_rank, rank_faults, RankedInput};
use super::view::Interface;
use crate::values::counts::Counts;
use crate::SpecError;

impl Interface<'_> {
    /// Every check of `Interface::parse`, the client hints included. Each offchain reader parses so.
    /// A program calls [`Self::parse_without_hints`].
    pub(super) fn validate(&self) -> Result<(), SpecError> {
        self.validate_without_hints()?;
        self.check_client_hints()
    }

    fn check_client_hints(&self) -> Result<(), SpecError> {
        let counts = self.counts()?;

        self.check_input_kinds(counts)?;
        self.check_keywords()?;
        self.check_sources(counts)?;
        self.check_rank()?;
        self.check_output_intent_sources()?;
        self.check_intent_checks()?;
        self.check_landed_outputs(counts)
    }

    /// A landed output is a scalar of fixed size, and a read reports none.
    fn check_landed_outputs(&self, counts: Counts) -> Result<(), SpecError> {
        let landed = self.landed_outputs()?;

        if self.is_read() && !landed.is_empty() {
            return Err(SpecError::BadCode);
        }

        landed.iter().try_for_each(|output| self.check_landed_output(counts, output))
    }

    /// A landed output's display names a mint. The planner reads its decimals from the chain.
    fn check_landed_output(&self, counts: Counts, output: &LandedOutputV1) -> Result<(), SpecError> {
        self.text(output.name)?;
        let value_type = output.value_type()?;

        if value_type.fixed_len().is_none() {
            return Err(SpecError::BadCode);
        }

        if matches!(output.display.get()?, super::entries::Display::AmountDecimals { .. }) {
            return Err(SpecError::BadIndex);
        }

        self.check_display(counts, value_type, output.display.get()?)
    }

    /// The ranked inputs keep the rank rule (`super::rank`). The first pass decodes each ranked
    /// input, so the second drops no decode error.
    fn check_rank(&self) -> Result<(), SpecError> {
        let inputs = self.inputs()?;

        inputs.iter().zip(0u8..).try_for_each(|(input, position)| self.ranked_input(input, position).map(|_| ()))?;

        let ranked =
            inputs.iter().zip(0u8..).filter_map(|(input, position)| self.ranked_input(input, position).ok().flatten());

        match rank_faults(ranked).next() {
            None => Ok(()),
            Some(_) => Err(SpecError::BadCode),
        }
    }

    fn ranked_input(&self, input: &InputV1, position: u8) -> Result<Option<RankedInput>, SpecError> {
        let Some(rank) = input.rank()? else { return Ok(None) };

        Ok(Some(RankedInput {
            position,
            rank,
            value_type: input.value_type()?,
            filled_by_read: matches!(
                self.input_source(crate::Index::new(position))?,
                Some(super::InputSource::From { .. })
            ),
            bound_rank: bound_rank(self.post_conditions()?, position),
        }))
    }

    /// Each input and each output names one kind at most, as a kind of a labels list spells it.
    fn check_input_kinds(&self, counts: Counts) -> Result<(), SpecError> {
        core::str::from_utf8(self.suggestions_name()?).map_err(|_| SpecError::BadCode)?;

        let inputs = counts.inputs.unwrap_or_default();
        let outputs = counts.outputs.unwrap_or_default();

        crate::values::input_checks::check_input_kinds(self, self.input_kinds()?, inputs, outputs)
    }
}
