//! The UX lint: rules that keep a typed command and the texts around it readable, so that a team
//! that writes its own definitions cannot publish a command that a person cannot type or read.
//!
//! The rules read the source JSON, not the compiled bytes, because a finding names the field to fix
//! and some rules read fields that are not on the wire: `examples` and `unranked`. Each rule reads
//! one document, the read interfaces that it names, and the other actions of the tree:
//!
//! - text: every `applies` check has a `message`, and no display or message holds a raw address, an
//!   input key, or doubled punctuation;
//! - units: every amount takes its unit from a mint that the wallet knows before it plans;
//! - bounds: a bound that a quote fills has a unit, and the interface ranks one, or says why not;
//! - grammar: no two approved actions read one command, and no filler word of a display starts the
//!   words of an option;
//! - examples: each approved action has examples, and each example renders its sentence;
//! - settlement: an implementation of a request, whose display says `later`, says `later` too.
//!
//! The compiler checks the rest of what a command needs: a display names every required input, and
//! an implementation's message prints every input that it declares. The caller sets the level of
//! these findings. `sdp-intents lint` blocks them, except where its UX baseline holds them for a
//! published document.

mod bounds;
mod examples;
mod grammar;
mod model;
mod settlement;
mod text;
mod units;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use serde_json::Value;

use crate::diagnostic::Diagnostic;
use model::Interface;

/// The UX findings of each document of a tree, in the order of `texts`. A text that is not a JSON
/// object has none, because the compile reports it.
pub fn ux_findings(texts: &[&str]) -> Vec<Vec<Diagnostic>> {
    let values: Vec<Option<Value>> = texts.iter().map(|text| serde_json::from_str(text).ok()).collect();
    let interfaces: HashMap<&str, Interface<'_>> =
        values.iter().flatten().filter_map(Interface::of).map(|interface| (interface.id, interface)).collect();
    let tree = Tree { interfaces };
    let ambiguous = grammar::ambiguous_verbs(&tree);

    values
        .iter()
        .map(|value| {
            let Some(value) = value else { return Vec::new() };

            match Interface::of(value) {
                Some(interface) => tree.interface_findings(&interface, &ambiguous),
                None => {
                    let settlement = settlement::finding(value, &tree);

                    text::implementation_findings(value, &tree).into_iter().chain(settlement).collect()
                }
            }
        })
        .collect()
}

/// The interfaces of the tree by id, which a rule reads to find a read's outputs and inputs.
pub(crate) struct Tree<'v> {
    interfaces: HashMap<&'v str, Interface<'v>>,
}

impl<'v> Tree<'v> {
    fn interface(&self, range: &str) -> Option<&Interface<'v>> {
        self.interfaces.get(range.split('@').next().unwrap_or_default())
    }

    fn interface_findings(&self, interface: &Interface<'_>, ambiguous: &grammar::Ambiguous) -> Vec<Diagnostic> {
        let phrase = grammar::Phrase::of(interface, self);

        [
            text::interface_findings(interface),
            units::findings(interface, self),
            bounds::findings(interface),
            ambiguous.findings(interface.id),
            phrase.as_ref().map(grammar::filler_findings).unwrap_or_default(),
            examples::findings(interface),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}
