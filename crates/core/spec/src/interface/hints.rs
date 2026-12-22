//! The checks of what the client-hint tables hold: suggestions, keywords, input sources and reads,
//! the rank rule, and output intent sources. `publish` skips these checks. `execute` reads one hint,
//! whether a signer input is new, and validates its bytes there. Every offchain reader runs the
//! checks through [`Interface::parse`]. A document whose hints fail them still publishes, and no
//! client can use it.

use super::entries::InputV1;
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
        self.check_output_intent_sources()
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
