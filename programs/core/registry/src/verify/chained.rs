//! Inputs that read a measured output of an earlier step. The intent states zero for such an input.
//! `execute` measures the output after the earlier step, and writes the value over the zero before
//! the step builds. The text names the output and prints no number.
//!
//! 1. The output is an increase of a holding that is not zero, or an account field.
//! 2. The input has the type of the output.
//! 3. The later step limits the outflow of an input that reads an increase, from the owner and of the
//!    mint of the output. So the text of the earlier step names what the later step spends.
//! 4. One input reads what a step added to a holding. A second input would spend it again. Any
//!    number of inputs read a field.
//! 5. The stated value is zero, because the text does not print it.
//!
//! A field is the value after the step of a field of an account that the step writes, which the
//! named program owns. Nothing bounds it.

use alloc::borrow::{Cow, ToOwned};
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use anchor_lang::prelude::*;
use intents_engine::{MeasuredBy, MeasuredField, Recipe};
use intents_guards::{GuardedAccount, HoldingBefore};
use intents_render::{printable, ChainedText};
use intents_spec::wire::{IndexSet, Inputs, MeasuredOutputs};
use intents_spec::{BaseType, Holding, Index, Intent, ValueType};

use crate::error::RegistryError;
use crate::instructions::StepArgs;
use crate::intent_args::ChainedInput;
use crate::verify::build::StepBuild;
use crate::verify::refused;

/// A measured output of a step of the bundle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StepOutput {
    step: usize,
    output: Index<MeasuredOutputs>,
}

impl StepOutput {
    fn of(reference: &ChainedInput) -> Self {
        Self { step: reference.step(), output: reference.output() }
    }
}

/// The inputs of a step that read a measured output.
#[derive(Clone, Copy)]
pub struct ChainedMask(pub(super) IndexSet<Inputs>);

impl ChainedMask {
    pub const NONE: Self = Self(IndexSet::EMPTY);

    pub fn of(step: &StepArgs<'_>) -> Result<Self> {
        let inputs = step.chained.into_iter().flatten().map(|reference| reference.input());

        Ok(Self(IndexSet::of(inputs).map_err(|_| RegistryError::ChainInputInvalid)?))
    }
}

/// A measured output that an input of a later step can read.
#[derive(Clone)]
pub struct SourceOutput {
    output: StepOutput,
    name: String,
    value_type: ValueType,
    by: MeasuredBy,
}

impl SourceOutput {
    /// `outputs` holds the outputs of the step in borsh.
    pub fn of(recipe: &Recipe<'_>, outputs: &[u8], output: StepOutput) -> Result<Self> {
        let source = recipe.measured_source(outputs, output.output).map_err(refused)?;
        let source = source.ok_or(RegistryError::ChainSourceUnmeasured)?;
        let name = printable(source.name).map_err(|_| RegistryError::ChainSourceUnmeasured)?.to_owned();

        Ok(Self { output, name, value_type: source.value_type, by: source.by })
    }

    /// Whether `other` and this output measure what one step added to one holding.
    fn same_increase(&self, other: &Self) -> bool {
        let same_holding = match (self.by, other.by) {
            (MeasuredBy::Increase(holding), MeasuredBy::Increase(other)) => holding == other,
            (MeasuredBy::Increase(_) | MeasuredBy::Field(_), MeasuredBy::Field(_))
            | (MeasuredBy::Field(_), MeasuredBy::Increase(_)) => false,
        };

        same_holding && self.output.step == other.output.step
    }
}

/// An output, with what `execute` keeps of the accounts before the calls of the step.
pub struct UnmeasuredOutput {
    output: SourceOutput,
    before: Before,
}

enum Before {
    Increase(HoldingBefore),
    Field(MeasuredField),
}

impl UnmeasuredOutput {
    /// `accounts` holds the state of each account that the calls can change, and the fee payer.
    pub fn of(recipe: &Recipe<'_>, output: SourceOutput, accounts: &[GuardedAccount<'_>]) -> Result<Self> {
        let before = match output.by {
            MeasuredBy::Increase(Holding { owner, mint }) => {
                let kinds: Vec<_> = recipe.account_kinds().and_then(Iterator::collect).map_err(refused)?;

                Before::Increase(HoldingBefore::of(owner, mint, accounts, &kinds).map_err(not_measured)?)
            }
            MeasuredBy::Field(field) => Before::Field(field),
        };

        Ok(Self { output, before })
    }

    /// A step that adds nothing leaves nothing to spend. A field is read from `written`, the accounts
    /// that the calls of the step can change.
    pub fn measure(
        &self,
        after: &[GuardedAccount<'_>],
        written: &[GuardedAccount<'_>],
    ) -> Result<MeasuredOutput<u128>> {
        let value = match &self.before {
            Before::Increase(before) => {
                let amount = before.received(after).map_err(not_measured)?;
                require!(amount > 0, RegistryError::ChainSourceUnmeasured);

                u128::from(amount)
            }
            Before::Field(field) => {
                let account = written.iter().find(|account| *account.address == field.address);
                let account = account.ok_or(RegistryError::ChainSourceUnmeasured)?;

                field.value(account.data, account.owner).map_err(not_measured)?
            }
        };

        Ok(MeasuredOutput { output: self.output.clone(), amount: value })
    }
}

fn not_measured(error: impl core::fmt::Debug) -> anchor_lang::Error {
    msg!("measured output: {:?}", error);

    RegistryError::ChainSourceUnmeasured.into()
}

/// A measured output of an earlier step. `A` is the measured value in `execute`, and `()` when the
/// text renders, because no step has run.
#[derive(Clone)]
pub struct MeasuredOutput<A> {
    output: SourceOutput,
    amount: A,
}

impl MeasuredOutput<()> {
    pub fn unmeasured(output: SourceOutput) -> Self {
        Self { output, amount: () }
    }
}

/// The measured outputs of the earlier steps that no input has read.
pub struct UnspentOutputs<'b, A> {
    steps: &'b [StepArgs<'b>],
    unspent: Vec<MeasuredOutput<A>>,
}

impl<'b, A: Clone> UnspentOutputs<'b, A> {
    pub fn new(steps: &'b [StepArgs<'b>]) -> Self {
        Self { steps, unspent: Vec::new() }
    }

    /// The outputs of the step at `position` that an input of the bundle reads.
    pub fn read_outputs(&self, position: usize) -> Vec<StepOutput> {
        let references = self.steps.iter().filter_map(|step| step.chained).flatten();

        references.map(StepOutput::of).filter(|output| output.step == position).collect()
    }

    pub fn add(&mut self, measured: Vec<MeasuredOutput<A>>) {
        self.unspent.extend(measured);
    }

    /// The output that each chained input of `step` reads. An output of the same step or of a later step is
    /// not there yet.
    pub fn take(&mut self, step: &StepArgs<'_>) -> Result<ChainedInputs<A>> {
        let Some(references) = step.chained else { return Ok(ChainedInputs { inputs: Vec::new() }) };
        let ascending = references.is_sorted_by(|first, second| first.input() < second.input());
        require!(ascending && !references.is_empty(), RegistryError::ChainInputInvalid);

        let inputs = references.iter().map(|reference| self.take_input(reference)).collect::<Result<_>>()?;

        Ok(ChainedInputs { inputs })
    }

    /// Two outputs of one step can measure the same holding, so both are spent. A field stays.
    fn take_input(&mut self, reference: &ChainedInput) -> Result<ReadInput<A>> {
        let output = StepOutput::of(reference);
        let measured = self.unspent.iter().find(|measured| measured.output.output == output).cloned();
        let measured = measured.ok_or(RegistryError::ChainSourceMissing)?;

        self.unspent.retain(|other| !other.output.same_increase(&measured.output));

        Ok(ReadInput { input: reference.input(), measured })
    }
}

/// The chained inputs of one step with the output that each one reads.
pub struct ChainedInputs<A> {
    inputs: Vec<ReadInput<A>>,
}

struct ReadInput<A> {
    input: Index<Inputs>,
    measured: MeasuredOutput<A>,
}

impl<A> ChainedInputs<A> {
    /// Fails unless `intent` states zero for each input.
    pub fn check_stated(&self, intent: &[u8]) -> Result<()> {
        match self.inputs.is_empty() {
            true => Ok(()),
            false => self.stated_ranges(intent).map(drop),
        }
    }

    pub fn texts(&self) -> Vec<ChainedText<'_>> {
        self.inputs.iter().map(ReadInput::text).collect()
    }

    /// Where each chained input sits in `intent`, once its stated value is zero. Each input shares no
    /// byte with another input.
    fn stated_ranges(&self, intent: &[u8]) -> Result<Vec<Range<usize>>> {
        let parsed = Intent::parse(intent).map_err(refused)?;

        self.inputs.iter().map(|read| read.stated_range(&parsed)).collect()
    }

    /// The rules of the step that reads the amounts. The registry holds no build of a remote recipe
    /// that it can repeat at the amount, so such a recipe reads none.
    pub fn check_sinks(&self, recipe: &Recipe<'_>, outputs: &[u8]) -> Result<()> {
        if self.inputs.is_empty() {
            return Ok(());
        }

        require!(StepBuild::of(recipe)?.rebuilt(), RegistryError::ChainNotAllowed);

        self.inputs.iter().try_for_each(|read| read.check_sink(recipe, outputs))
    }
}

impl ChainedInputs<u128> {
    /// `intent` with each chained input at its measured value. A value fits the width of its output.
    pub fn fill<'i>(&self, intent: &'i [u8]) -> Result<Cow<'i, [u8]>> {
        if self.inputs.is_empty() {
            return Ok(Cow::Borrowed(intent));
        }

        let ranges = self.stated_ranges(intent)?;
        let mut filled = intent.to_vec();
        for (read, range) in self.inputs.iter().zip(ranges) {
            let value = read.measured.amount.to_le_bytes();
            let value = value.get(..range.len()).ok_or(RegistryError::ChainInputInvalid)?;
            write_value(&mut filled, range, value).ok_or(RegistryError::ChainInputInvalid)?;
        }

        Ok(Cow::Owned(filled))
    }
}

impl<A> ReadInput<A> {
    fn text(&self) -> ChainedText<'_> {
        let SourceOutput { output, name, .. } = &self.measured.output;

        ChainedText { input: self.input, output: name, step: output.step }
    }

    fn stated_range(&self, intent: &Intent<'_>) -> Result<Range<usize>> {
        let invalid = |_| RegistryError::ChainInputInvalid;
        let stated = intent.input(self.input.into()).map_err(invalid)?;
        let width = self.measured.output.value_type.fixed_len();
        require!(Some(stated.len()) == width && stated.iter().all(|byte| *byte == 0), RegistryError::ChainInputInvalid);

        let range = intent.input_range(self.input.into()).map_err(invalid)?;
        let inputs = intent.intent_inputs().map_err(invalid)?;
        for index in (0..inputs.len()).filter(|index| *index != usize::from(self.input)) {
            let index = u8::try_from(index).map_err(|_| RegistryError::ChainInputInvalid)?;
            let other = intent.input_range(Index::new(index)).map_err(invalid)?;
            require!(disjoint(&range, &other), RegistryError::ChainInputInvalid);
        }

        Ok(range)
    }

    /// The input is required and has the type of the output. An increase is a `u64`.
    fn check_sink(&self, recipe: &Recipe<'_>, outputs: &[u8]) -> Result<()> {
        let source = &self.measured.output;
        let inputs = recipe.interface().inputs().map_err(refused)?;
        let input = inputs.get(usize::from(self.input)).ok_or(RegistryError::ChainInputInvalid)?;
        let value_type = input.value_type().map_err(refused)?;
        require!(!input.optional() && value_type == source.value_type, RegistryError::ChainInputInvalid);

        match source.by {
            MeasuredBy::Increase(holding) => {
                require!(value_type.base == BaseType::U64, RegistryError::ChainInputInvalid);

                self.check_spends(recipe, outputs, &holding)
            }
            MeasuredBy::Field(_) => Ok(()),
        }
    }

    /// Each maximum that the input sets is of the output's holding, and one of them is an outflow.
    fn check_spends(
        &self,
        recipe: &Recipe<'_>,
        outputs: &[u8],
        holding: &Holding<intents_spec::Address>,
    ) -> Result<()> {
        let source_holding = Holding { owner: &holding.owner, mint: &holding.mint };
        let mut limits = recipe.conditions_limited_by(self.input, outputs).map_err(refused)?;
        let outflow_limited = limits.try_fold(false, |outflow_limited, condition| {
            let condition = condition.map_err(refused)?;
            let of_source = condition.limit().is_some_and(|limit| limit.holding() == source_holding);
            require!(of_source, RegistryError::ChainSinkMismatch);

            Ok::<_, anchor_lang::Error>(outflow_limited || condition.outflow().is_some())
        })?;
        require!(outflow_limited, RegistryError::ChainSinkMismatch);

        Ok(())
    }
}

/// Whether two ranges share no byte. An empty range shares none.
pub(super) fn disjoint(first: &Range<usize>, second: &Range<usize>) -> bool {
    first.is_empty() || second.is_empty() || first.end <= second.start || second.end <= first.start
}

/// `None` when `range` is not as long as `value`, or not inside `intent`.
pub(super) fn write_value(intent: &mut [u8], range: Range<usize>, value: &[u8]) -> Option<()> {
    let stated = intent.get_mut(range)?;
    (stated.len() == value.len()).then(|| stated.copy_from_slice(value))
}
