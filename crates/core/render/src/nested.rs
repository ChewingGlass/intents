//! The nested text of an intent that a stored transaction runs later: the intent that a multisig
//! proposal stores, or that a vote approves. The intent did not run. Its outputs are the ones that
//! the stored `execute` states, and `execute` compares them with its build when it runs. An intent
//! that no stored `execute` holds, such as a scheduled action, prints its outputs as unmeasured.

use alloc::string::String;

use intents_engine::{Chain, Recipe};
use intents_spec::Address;

use crate::{Names, OutputValues, RenderError, Values};

/// A nested intent: its documents, its intent, and its outputs.
#[derive(Clone, Copy)]
pub struct NestedIntent<'a> {
    pub interface: &'a [u8],
    pub implementation: &'a [u8],
    pub intent: &'a [u8],
    pub outputs: OutputValues<'a>,
}

/// The nested text ([`crate::MessagePart::nested_text`]), with the outer message's `names`.
pub fn nested_intent_text<C: Chain>(
    nested: &NestedIntent<'_>,
    chain: &C,
    names: Names<'_>,
) -> Result<String, RenderError> {
    let nobody = Address::default();
    let payers = intents_engine::Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(nested.interface, nested.implementation, nested.intent, payers)?;

    if recipe.stated_intent()?.is_some() || !nested.outputs.intent_hashes(&recipe)?.is_empty() {
        return Err(RenderError::NestedIntent);
    }

    let values = Values { outputs: nested.outputs, names, ..Values::new(&recipe, chain) };

    Ok(values.nested_part()?.nested_text())
}

/// The nested intent's interface display, for a title that people read.
#[cfg(not(target_os = "solana"))]
pub fn nested_intent_display<C: Chain>(
    nested: &NestedIntent<'_>,
    chain: &C,
    names: Names<'_>,
) -> Result<String, RenderError> {
    let nobody = Address::default();
    let payers = intents_engine::Payers { fee: &nobody, rent: &nobody };
    let recipe = Recipe::parse_published(nested.interface, nested.implementation, nested.intent, payers)?;
    let values = Values { outputs: nested.outputs, names, ..Values::new(&recipe, chain) };

    values.render(recipe.interface().display()?, crate::Column::Display)
}

/// The nested text of a stored message that is not one `execute`. Nobody can rebuild its intent, so
/// the text prints `output`, the intent output that names the message.
#[cfg(not(target_os = "solana"))]
pub fn unchecked_message_text(output: &[u8; 32]) -> String {
    ["Unknown transaction, SHA-256 ", &crate::hex_text(output), "\nChecked: none"].concat()
}
