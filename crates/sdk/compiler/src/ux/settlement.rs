//! A request: the transaction moves the money in, and the provider settles the rest later, outside
//! the transaction (`DESIGN.md`, 4.15). No guarantee covers what the provider pays, so the person
//! must read that it comes later. A request's display says `later`, such as `paid later in
//! {inputs.asset}`, and no key marks a request. So the display is the mark, and each
//! implementation's message must say `later` too.

use serde_json::Value;

use super::text::literal;
use super::Tree;
use crate::diagnostic::{Code, Diagnostic};

const LATER: &str = "later";

/// A finding when the implementation's interface is a request and its message does not say `later`.
pub(super) fn finding(value: &Value, tree: &Tree<'_>) -> Option<Diagnostic> {
    let interface = value.get("implements").and_then(Value::as_str).and_then(|range| tree.interface(range))?;
    let message = value.get("message").and_then(Value::as_str)?;

    (says_later(interface.display) && !says_later(message)).then(|| {
        Diagnostic::new(Code::UnstatedSettlement, "/message", "the message does not say that the request settles later")
            .help("say who settles and when, such as `Hastra pays later, with no deadline`")
    })
}

/// Whether the literal text of `template` holds the word `later`.
fn says_later(template: &str) -> bool {
    literal(template).split(|c: char| !c.is_ascii_alphabetic()).any(|word| word.eq_ignore_ascii_case(LATER))
}
