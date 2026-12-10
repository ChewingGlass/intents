//! A bound that a quote suggests, such as a swap's minimum out. The person states it, so it needs a
//! unit. When several routes apply, the wallet orders them by the bound that their quotes give, so
//! the interface ranks one bound. An interface whose routes give one answer states `unranked`, a
//! sentence that says why. `unranked` is definitions metadata, and no document holds it.

use super::model::Interface;
use crate::diagnostic::{Code, Diagnostic};

const UNRANKED: &str = "unranked";

pub(super) fn findings(interface: &Interface<'_>) -> Vec<Diagnostic> {
    if interface.read {
        return Vec::new();
    }

    let bounds = interface.bounds();
    let unitless = bounds.iter().filter(|bound| bound.is_integer() && bound.amount_unit().is_none()).map(|bound| {
        Diagnostic::new(
            Code::UnresolvedUnit,
            &format!("{}/name", bound.pointer()),
            format!("the bound `{}` that a read suggests has no unit, so the person types a bare whole number", bound.name),
        )
        .help("give it `\"display\": { \"amount\": { \"mint\": ... } }` with a literal mint, an input, or an output that the read reports")
    });

    let ranked = interface.inputs.iter().any(|input| input.rank().is_some());
    let unranked = interface.value.get(UNRANKED);
    let reason = unranked.map(|value| value.as_str().map(str::trim).filter(|reason| !reason.is_empty()));
    let quoted = bounds.iter().find(|bound| bound.is_integer());
    let rank = match (quoted, ranked, reason) {
        (Some(bound), false, None) => Some(
            Diagnostic::new(
                Code::UnrankedBound,
                &format!("{}/name", bound.pointer()),
                format!("the bound `{}` comes from a quote, and the interface ranks no input", bound.name),
            )
            .help("add `\"rank\": \"higher\"` to a minimum or `\"rank\": \"lower\"` to a maximum, or state `\"unranked\": \"<why the routes need no order>\"`"),
        ),
        (_, _, Some(None)) => Some(
            Diagnostic::new(Code::UnrankedBound, &format!("/{UNRANKED}"), "`unranked` is not a sentence")
                .help("say why the routes need no order, such as `one implementation serves every pool`"),
        ),
        (_, true, Some(Some(_))) => Some(
            Diagnostic::new(Code::UnrankedBound, &format!("/{UNRANKED}"), "the interface ranks an input and states `unranked`")
                .at_key()
                .help("remove `unranked`"),
        ),
        (None, false, Some(Some(_))) => Some(
            Diagnostic::new(Code::UnrankedBound, &format!("/{UNRANKED}"), "the interface has no bound that a quote fills")
                .at_key()
                .help("remove `unranked`"),
        ),
        (Some(_), true, None) | (None, true, None) | (None, false, None) | (Some(_), false, Some(Some(_))) => None,
    };

    unitless.chain(rank).collect()
}
