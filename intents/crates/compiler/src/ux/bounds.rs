//! A bound that a quote suggests, such as a swap's minimum out. The person states it, so it needs a
//! unit. When several routes apply, the wallet orders them by the bound that their quotes give, so
//! the interface ranks one bound.
//!
//! Two keys state a reason in place of a fix. `unranked` says why the routes give one answer.
//! `baseUnits` maps a bound to why it has no unit, such as a mint that the intent creates with
//! decimals that the protocol fixes. Both are definitions metadata, and no document holds them.

use serde_json::Value;

use super::model::{Input, Interface};
use crate::diagnostic::{Code, Diagnostic};

const UNRANKED: &str = "unranked";
const BASE_UNITS: &str = "baseUnits";

/// A reason that a document states in place of a rule's fix.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reason {
    Absent,
    NotASentence,
    Stated,
}

impl Reason {
    fn of(value: Option<&Value>) -> Self {
        match value.map(|value| value.as_str().map(str::trim).is_some_and(|reason| !reason.is_empty())) {
            None => Self::Absent,
            Some(false) => Self::NotASentence,
            Some(true) => Self::Stated,
        }
    }

    fn finding(self, code: Code, pointer: &str) -> Option<Diagnostic> {
        (self == Self::NotASentence).then(|| {
            let key = pointer.trim_start_matches('/');

            Diagnostic::new(code, pointer, format!("`{key}` is not a sentence"))
                .help("say why the rule does not apply, such as `one implementation serves every pool`")
        })
    }
}

pub(super) fn findings(interface: &Interface<'_>) -> Vec<Diagnostic> {
    if interface.read {
        return Vec::new();
    }

    let bounds = interface.bounds();

    unit_findings(interface, &bounds).into_iter().chain(rank_finding(interface, &bounds)).collect()
}

/// A key that states a reason where the rule finds nothing to excuse.
fn needless(code: Code, pointer: &str, message: String) -> Diagnostic {
    Diagnostic::new(code, pointer, message).at_key().help("remove it")
}

fn unit_findings(interface: &Interface<'_>, bounds: &[&Input<'_>]) -> Vec<Diagnostic> {
    let stated = interface.value.get(BASE_UNITS);
    let reasons = stated.and_then(Value::as_object);
    let reason = |name: &str| Reason::of(reasons.and_then(|reasons| reasons.get(name)));

    let unitless = bounds.iter().filter(|bound| bound.is_integer() && bound.amount_unit().is_none());
    let missing = unitless.filter(|bound| reason(bound.name) == Reason::Absent).map(|bound| {
        Diagnostic::new(
            Code::UnresolvedUnit,
            &format!("{}/name", bound.pointer()),
            format!("the bound `{}` that a read suggests has no unit, so the person types a bare whole number", bound.name),
        )
        .help(format!(
            "give it `\"display\": {{ \"amount\": {{ \"mint\": ... }} }}` with a literal mint, an input, or an output that the read reports, or state `\"{BASE_UNITS}\": {{ \"{}\": \"<why it has no unit>\" }}`",
            bound.name
        ))
    });

    let not_an_object = stated.filter(|value| !value.is_object()).map(|_| {
        Diagnostic::new(Code::UnresolvedUnit, &format!("/{BASE_UNITS}"), format!("`{BASE_UNITS}` is not an object"))
            .help("map each bound to why it has no unit")
    });
    let stated_reasons =
        reasons.into_iter().flatten().filter_map(|(name, value)| base_units_finding(interface, bounds, name, value));

    missing.chain(not_an_object).chain(stated_reasons).collect()
}

/// The finding of the `baseUnits` reason for the input `name`, if it excuses nothing.
fn base_units_finding(
    interface: &Interface<'_>,
    bounds: &[&Input<'_>],
    name: &str,
    value: &Value,
) -> Option<Diagnostic> {
    let pointer = format!("/{BASE_UNITS}/{name}");
    let bound = bounds.iter().any(|bound| bound.name == name && bound.is_integer());
    let has_unit = interface.input(name).is_some_and(|input| input.amount_unit().is_some());

    match (Reason::of(Some(value)), bound, has_unit) {
        (Reason::NotASentence, _, _) => Reason::NotASentence.finding(Code::UnresolvedUnit, &pointer),
        (_, true, true) => Some(needless(
            Code::UnresolvedUnit,
            &pointer,
            format!("the bound `{name}` has a unit and states `{BASE_UNITS}`"),
        )),
        (_, false, _) => Some(needless(
            Code::UnresolvedUnit,
            &pointer,
            format!("`{name}` is no whole-number bound that a read suggests"),
        )),
        (Reason::Absent | Reason::Stated, true, false) => None,
    }
}

fn rank_finding(interface: &Interface<'_>, bounds: &[&Input<'_>]) -> Option<Diagnostic> {
    let ranked = interface.inputs.iter().any(|input| input.rank().is_some());
    let reason = Reason::of(interface.value.get(UNRANKED));
    let quoted = bounds.iter().find(|bound| bound.is_integer());
    let pointer = format!("/{UNRANKED}");

    match (quoted, ranked, reason) {
        (Some(bound), false, Reason::Absent) => Some(
            Diagnostic::new(
                Code::UnrankedBound,
                &format!("{}/name", bound.pointer()),
                format!("the bound `{}` comes from a quote, and the interface ranks no input", bound.name),
            )
            .help("add `\"rank\": \"higher\"` to a minimum or `\"rank\": \"lower\"` to a maximum, or state `\"unranked\": \"<why the routes need no order>\"`"),
        ),
        (_, _, Reason::NotASentence) => reason.finding(Code::UnrankedBound, &pointer),
        (_, true, Reason::Stated) => {
            Some(needless(Code::UnrankedBound, &pointer, "the interface ranks an input and states `unranked`".to_owned()))
        }
        (None, false, Reason::Stated) => {
            Some(needless(Code::UnrankedBound, &pointer, "the interface has no bound that a quote fills".to_owned()))
        }
        (Some(_), true, Reason::Absent)
        | (None, true, Reason::Absent)
        | (None, false, Reason::Absent)
        | (Some(_), false, Reason::Stated) => None,
    }
}
