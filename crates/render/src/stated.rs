//! The nested text of a stated intent input, such as a multisig proposal's transaction. The intent
//! did not run, so a template that names an account or a payer does not render. Its outputs come from
//! its build, which the recipe's builder checks against the stated intent's own builder
//! (`sdp_intents_spec::builder::StatedBuild`).

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use sdp_intents_engine::{Chain, Recipe};
use sdp_intents_spec::builder::StepIntent;
use sdp_intents_spec::{Address, DerivedStepIntent, Implementation, Intent};

use crate::{Column, MessagePart, Name, NestedChecks, Publisher, RenderError, Values};

/// A stated intent, or a step of a stated flow: its documents, its intent, and its build's outputs.
#[derive(Clone, Copy)]
pub struct StatedIntent<'a> {
    pub interface: &'a [u8],
    pub implementation: &'a [u8],
    pub intent: &'a [u8],
    pub outputs: &'a [u8],
}

/// The stated intent's nested text ([`crate::MessagePart::nested_text`]), with the outer message's
/// `names`. Its id takes the name in `publishers` of its implementation's publisher. Its checks are
/// the ones that its options state, which a stored check runs.
pub fn stated_intent_message<C: Chain>(
    stated: &StatedIntent<'_>,
    chain: &C,
    names: &[Name],
    publishers: &[Publisher],
) -> Result<String, RenderError> {
    stated_intent_message_in(stated, chain, names, publishers, Column::Message)
}

pub fn stated_intent_message_in<C: Chain>(
    stated: &StatedIntent<'_>,
    chain: &C,
    names: &[Name],
    publishers: &[Publisher],
    column: Column,
) -> Result<String, RenderError> {
    Ok(stated_intent_part(stated, chain, names, publishers, column)?.nested_text())
}

fn stated_intent_part<C: Chain>(
    stated: &StatedIntent<'_>,
    chain: &C,
    names: &[Name],
    publishers: &[Publisher],
    column: Column,
) -> Result<MessagePart, RenderError> {
    let nobody = Address::default();
    let payers = sdp_intents_engine::Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(stated.interface, stated.implementation, stated.intent, payers)?;

    if recipe.stated_intent()?.is_some() {
        return Err(RenderError::BadTemplate);
    }

    let values = Values { outputs: stated.outputs, names, ..Values::new(&recipe, chain) };

    values.nested_part(publishers, column, NestedChecks::Own)
}

/// The stated intent's interface display, for a title that people read. A flow's display names
/// the flow alone.
#[cfg(not(target_os = "solana"))]
pub fn stated_intent_display<C: Chain>(
    stated: &StatedIntent<'_>,
    chain: &C,
    names: &[Name],
) -> Result<String, RenderError> {
    let nobody = Address::default();
    let payers = sdp_intents_engine::Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(stated.interface, stated.implementation, stated.intent, payers)?;
    let values = Values { outputs: stated.outputs, names, ..Values::new(&recipe, chain) };

    values.render(recipe.interface().display()?, Column::Display)
}

/// The flow's nested text, with each step's under it, as [`crate::flow_text`] writes them. One
/// transaction holds every step.
pub fn stated_flow_message<C: Chain>(
    flow: &StatedIntent<'_>,
    steps: &[StatedIntent<'_>],
    chain: &C,
    names: &[Name],
    publishers: &[Publisher],
) -> Result<String, RenderError> {
    stated_flow_message_in(flow, steps, chain, names, publishers, Column::Message)
}

pub fn stated_flow_message_in<C: Chain>(
    flow: &StatedIntent<'_>,
    steps: &[StatedIntent<'_>],
    chain: &C,
    names: &[Name],
    publishers: &[Publisher],
    column: Column,
) -> Result<String, RenderError> {
    let flow = flow_part(flow, chain, names, publishers, column)?;
    let steps = steps
        .iter()
        .map(|step| stated_intent_part(step, chain, names, publishers, column))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(crate::flow_text(&flow, &steps))
}

/// A recipe fills most of a 4 KB onchain stack frame, so each function that holds one holds nothing
/// else that is large.
fn flow_part<C: Chain>(
    flow: &StatedIntent<'_>,
    chain: &C,
    names: &[Name],
    publishers: &[Publisher],
    column: Column,
) -> Result<MessagePart, RenderError> {
    let nobody = Address::default();
    let payers = sdp_intents_engine::Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(flow.interface, flow.implementation, flow.intent, payers)?;
    let values = Values { names, ..Values::new(&recipe, chain) };

    values.nested_part(publishers, column, NestedChecks::Own)
}

/// The intent of the step at `position` of a stated flow, which the flow's build holds whole or
/// derives (`sdp_intents_spec::DerivedStepIntent`). `flow` is the flow's implementation document.
pub fn stated_step_intent<'s>(
    flow: &[u8],
    flow_intent: &[u8],
    position: u8,
    step: StepIntent<'s>,
) -> Result<Cow<'s, [u8]>, RenderError> {
    let versions = match step {
        StepIntent::Carried(intent) => return Ok(Cow::Borrowed(intent)),
        StepIntent::Derived(versions) => versions,
    };
    let derived = DerivedStepIntent {
        flow: Implementation::parse_published(flow)?,
        flow_intent: Intent::parse(flow_intent)?,
        step: position,
        versions,
    };
    let mut bytes = vec![0; derived.byte_len()?];
    derived.write(&mut bytes)?;

    Ok(Cow::Owned(bytes))
}
