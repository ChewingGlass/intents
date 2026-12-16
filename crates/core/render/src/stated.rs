//! The nested text of a stated intent input, such as a multisig proposal's transaction. The intent
//! did not run, so a template that names an account or a payer does not render. Its outputs come from
//! its build, which the recipe's builder checks against the stated intent's own builder
//! (`intents_spec::builder::StatedBuild`).

use alloc::string::String;

use intents_engine::{Chain, Recipe};
use intents_spec::Address;

use crate::{Column, Name, NestedChecks, Publisher, RenderError, Values};

/// A stated intent: its documents, its intent, and its build's outputs.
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
    let nobody = Address::default();
    let payers = intents_engine::Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(stated.interface, stated.implementation, stated.intent, payers)?;

    if recipe.stated_intent()?.is_some() {
        return Err(RenderError::BadTemplate);
    }

    let values = Values { outputs: stated.outputs, names, ..Values::new(&recipe, chain) };

    Ok(values.nested_part(publishers, column, NestedChecks::Own)?.nested_text())
}

/// The stated intent's interface display, for a title that people read.
#[cfg(not(target_os = "solana"))]
pub fn stated_intent_display<C: Chain>(
    stated: &StatedIntent<'_>,
    chain: &C,
    names: &[Name],
) -> Result<String, RenderError> {
    let nobody = Address::default();
    let payers = intents_engine::Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(stated.interface, stated.implementation, stated.intent, payers)?;
    let values = Values { outputs: stated.outputs, names, ..Values::new(&recipe, chain) };

    values.render(recipe.interface().display()?, Column::Display)
}
