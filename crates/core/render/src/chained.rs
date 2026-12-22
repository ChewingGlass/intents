//! The words of an input that reads a landed output of an earlier step. The step spends the amount
//! that the output has when it lands, so the text names the output and the minimum that the registry
//! enforces: `{step 1 received, at least 0.52}`. A template and a label hold no brace,
//! and a string that holds one prints in quotes, so nothing else prints the same words.

use alloc::string::{String, ToString};

use intents_spec::template::text::is_plain_token;
use intents_spec::wire::Inputs;
use intents_spec::{Index, Placeholder, Template};

use crate::values::Values;
use crate::RenderError;

/// An input that reads `output`, a landed output of the earlier step at `step`, which counts from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainedText<'v> {
    pub input: Index<Inputs>,
    pub output: &'v str,
    pub step: usize,
}

impl ChainedText<'_> {
    /// `step <number> <output>`, with the number that the flow prints before the step. No check of
    /// `publish` reads an output's name.
    fn reference(&self) -> Result<String, RenderError> {
        match is_plain_token(self.output.as_bytes()) {
            true => Ok(["step ", &self.step.saturating_add(1).to_string(), " ", self.output].concat()),
            false => Err(RenderError::UnsafeText),
        }
    }

    pub(crate) fn amount(&self) -> Result<String, RenderError> {
        Ok(["{", &self.reference()?, "}"].concat())
    }

    pub(crate) fn amount_with_minimum(&self, minimum: &str) -> Result<String, RenderError> {
        Ok(["{", &self.reference()?, ", at least ", minimum, "}"].concat())
    }
}

impl<'r, C> Values<'r, '_, C> {
    pub(crate) fn chained_input(&self, input: Index<Inputs>) -> Option<&'r ChainedText<'r>> {
        self.chained.iter().find(|chained| chained.input == input)
    }

    /// Fails when `message` prints no value for a chained input. A chained input is present, so a
    /// segment that names it prints.
    pub(crate) fn check_chained_printed(&self, message: Template<'_>) -> Result<(), RenderError> {
        let prints = |input| message.placeholders().any(|placeholder| placeholder == Ok(Placeholder::Input(input)));

        match self.chained.iter().all(|chained| prints(chained.input)) {
            true => Ok(()),
            false => Err(RenderError::ChainedInputOmitted),
        }
    }
}
