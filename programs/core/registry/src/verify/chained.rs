//! Inputs that read a landed output of an earlier step. The intent states zero for such an input.
//! `execute` measures what the earlier step added to a holding, and writes that amount over the
//! zero before the step builds. The text names the output and prints no number.
//!
//! 1. The output is an increase of a holding, and the increase is not zero.
//! 2. The later step limits the outflow of the input, from the owner and of the mint of the output.
//!    So the text of the earlier step names what the later step spends.
//! 3. One input reads what a step added to a holding. A second input would spend it again.
//! 4. The stated amount is zero, because the text does not print it.

use alloc::borrow::{Cow, ToOwned};
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_guards::{GuardedAccount, HoldingBefore};
use intents_render::{printable, ChainedText};
use intents_spec::wire::{Inputs, LandedOutputs};
use intents_spec::{Address as SpecAddress, BaseType, Holding, Index, Intent, RecipeKind, ValueType};

use crate::error::RegistryError;
use crate::instructions::StepArgs;
use crate::intent_args::ChainedInput;
use crate::verify::{recipe_kind, refused};

/// A landed output of a step of the bundle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StepOutput {
    step: usize,
    output: Index<LandedOutputs>,
}

impl StepOutput {
    fn of(reference: &ChainedInput) -> Self {
        Self { step: reference.step(), output: reference.output() }
    }
}

/// A bit for each input of a step that reads a landed output. An input past the last bit has
/// none: a scope refuses a limit on it, and a check of `applies` reads its stated zero.
#[derive(Clone, Copy)]
pub struct ChainedMask(pub(super) u64);

impl ChainedMask {
    pub const NONE: Self = Self(0);

    pub fn of(step: &StepArgs<'_>) -> Self {
        let references = step.chained.into_iter().flatten();
        let bits = references.map(|reference| 1u64.checked_shl(u32::from(u8::from(reference.input()))).unwrap_or(0));

        Self(bits.fold(0, |mask, bit| mask | bit))
    }
}

/// A landed output that measures an increase of a holding.
#[derive(Clone)]
pub struct IncreaseOutput {
    output: StepOutput,
    name: String,
    value_type: ValueType,
    holding: Holding<SpecAddress>,
}

impl IncreaseOutput {
    /// `outputs` holds the outputs of the step in borsh.
    pub fn of(recipe: &Recipe<'_>, outputs: &[u8], output: StepOutput) -> Result<Self> {
        let increase = recipe.landed_increase(outputs, output.output).map_err(refused)?;
        let increase = increase.ok_or(RegistryError::ChainSourceUnmeasured)?;
        let name = printable(increase.name).map_err(|_| RegistryError::ChainSourceUnmeasured)?.to_owned();

        Ok(Self { output, name, value_type: increase.value_type, holding: increase.holding })
    }
}

/// An output with its holding before the calls of the step.
pub struct UnmeasuredOutput {
    output: IncreaseOutput,
    before: HoldingBefore,
}

impl UnmeasuredOutput {
    /// `accounts` holds the state of each account that the calls can change, and the fee payer.
    pub fn of(recipe: &Recipe<'_>, output: IncreaseOutput, accounts: &[GuardedAccount<'_>]) -> Result<Self> {
        let kinds = recipe.account_kinds().collect::<core::result::Result<Vec<_>, _>>();
        let Holding { owner, mint } = output.holding;
        let before = HoldingBefore::of(owner, mint, accounts, &kinds.map_err(refused)?).map_err(not_measured)?;

        Ok(Self { output, before })
    }

    /// A step that adds nothing leaves nothing to spend.
    pub fn measure(&self, after: &[GuardedAccount<'_>]) -> Result<Landed<u64>> {
        let amount = self.before.received(after).map_err(not_measured)?;
        require!(amount > 0, RegistryError::ChainSourceUnmeasured);

        Ok(Landed { output: self.output.clone(), amount })
    }
}

fn not_measured(error: intents_guards::GuardError) -> anchor_lang::Error {
    msg!("landed output: {:?}", error);

    RegistryError::ChainSourceUnmeasured.into()
}

/// A landed output of an earlier step. `A` is the measured amount in `execute`, and `()` when the
/// text renders, because no step has run.
#[derive(Clone)]
pub struct Landed<A> {
    output: IncreaseOutput,
    amount: A,
}

impl Landed<()> {
    pub fn unmeasured(output: IncreaseOutput) -> Self {
        Self { output, amount: () }
    }
}

/// The landed outputs of the earlier steps that no input has read.
pub struct UnspentOutputs<'b, A> {
    steps: &'b [StepArgs<'b>],
    unspent: Vec<Landed<A>>,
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

    pub fn add(&mut self, landed: Vec<Landed<A>>) {
        self.unspent.extend(landed);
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

    /// Two outputs of one step can measure the same holding, so both are spent.
    fn take_input(&mut self, reference: &ChainedInput) -> Result<ReadInput<A>> {
        let output = StepOutput::of(reference);
        let landed = self.unspent.iter().find(|landed| landed.output.output == output).cloned();
        let landed = landed.ok_or(RegistryError::ChainSourceMissing)?;

        self.unspent
            .retain(|other| other.output.output.step != output.step || other.output.holding != landed.output.holding);

        Ok(ReadInput { input: reference.input(), landed })
    }
}

/// The chained inputs of one step with the output that each one reads.
pub struct ChainedInputs<A> {
    inputs: Vec<ReadInput<A>>,
}

struct ReadInput<A> {
    input: Index<Inputs>,
    landed: Landed<A>,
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

    /// Where each chained input sits in `intent`, once its stated amount is zero. Each input shares
    /// no byte with another input.
    fn stated_ranges(&self, intent: &[u8]) -> Result<Vec<Range<usize>>> {
        let parsed = Intent::parse(intent).map_err(|error| refused(error.into()))?;

        self.inputs.iter().map(|read| read.stated_range(&parsed)).collect()
    }

    /// The rules of the step that reads the amounts. The registry holds no build of a remote recipe
    /// that it can repeat at the amount, so such a recipe reads none.
    pub fn check_sinks(&self, recipe: &Recipe<'_>, outputs: &[u8]) -> Result<()> {
        if self.inputs.is_empty() {
            return Ok(());
        }

        let built = matches!(recipe_kind(recipe)?, RecipeKind::Static | RecipeKind::Program);
        require!(built, RegistryError::ChainNotAllowed);

        self.inputs.iter().try_for_each(|read| read.check_sink(recipe, outputs))
    }
}

impl ChainedInputs<u64> {
    /// `intent` with each chained input at its amount.
    pub fn fill<'i>(&self, intent: &'i [u8]) -> Result<Cow<'i, [u8]>> {
        if self.inputs.is_empty() {
            return Ok(Cow::Borrowed(intent));
        }

        let ranges = self.stated_ranges(intent)?;
        let mut filled = intent.to_vec();
        for (read, range) in self.inputs.iter().zip(ranges) {
            write_amount(&mut filled, range, read.landed.amount).ok_or(RegistryError::ChainInputInvalid)?;
        }

        Ok(Cow::Owned(filled))
    }
}

impl<A> ReadInput<A> {
    fn text(&self) -> ChainedText<'_> {
        let IncreaseOutput { output, name, .. } = &self.landed.output;

        ChainedText { input: self.input, output: name, step: output.step }
    }

    fn stated_range(&self, intent: &Intent<'_>) -> Result<Range<usize>> {
        let invalid = |_| RegistryError::ChainInputInvalid;
        let stated = intent.input(self.input.into()).map_err(invalid)?;
        require!(stated == 0u64.to_le_bytes(), RegistryError::ChainInputInvalid);

        let range = intent.input_range(self.input.into()).map_err(invalid)?;
        let inputs = intent.intent_inputs().map_err(invalid)?;
        for index in (0..inputs.len()).filter(|index| *index != usize::from(self.input)) {
            let index = u8::try_from(index).map_err(|_| RegistryError::ChainInputInvalid)?;
            let other = intent.input_range(Index::new(index)).map_err(invalid)?;
            require!(disjoint(&range, &other), RegistryError::ChainInputInvalid);
        }

        Ok(range)
    }

    /// Each maximum that the input sets is of the output's holding, and one of them is an outflow.
    fn check_sink(&self, recipe: &Recipe<'_>, outputs: &[u8]) -> Result<()> {
        let source = &self.landed.output;
        let inputs = recipe.interface().inputs().map_err(|error| refused(error.into()))?;
        let input = inputs.get(usize::from(self.input)).ok_or(RegistryError::ChainInputInvalid)?;
        let value_type = input.value_type().map_err(|error| refused(error.into()))?;
        let amount = value_type.base == BaseType::U64 && !value_type.array && !input.optional();
        require!(amount && value_type == source.value_type, RegistryError::ChainInputInvalid);

        let mut limits = recipe.conditions_limited_by(self.input, outputs).map_err(refused)?;
        let outflow_limited = limits.try_fold(false, |outflow_limited, condition| {
            let condition = condition.map_err(refused)?;
            let of_source = condition.limit().is_some_and(|limit| limit.holding() == source.holding);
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

/// `None` when `range` is not eight bytes of `intent`.
pub(super) fn write_amount(intent: &mut [u8], range: Range<usize>, amount: u64) -> Option<()> {
    let stated: &mut [u8; 8] = intent.get_mut(range)?.try_into().ok()?;
    *stated = amount.to_le_bytes();

    Some(())
}
