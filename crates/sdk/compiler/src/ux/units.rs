//! An amount's unit. The wallet shows an amount as a decimal of its mint, and checks it against
//! what the vault holds, only when it knows the mint before it plans: a literal mint, an input, or
//! an output that a read reports. An output that only the implementation sets is known only after
//! the plan, so the person must type base units of a token that nothing names.

use serde_json::Value;

use super::model::{referenced, Interface};
use super::Tree;
use crate::diagnostic::{Code, Diagnostic};

/// Whether a read of the interface reports the output `name`, or the interface is the read.
fn reported(interface: &Interface<'_>, tree: &Tree<'_>, name: &str) -> bool {
    let own = interface.read && interface.outputs.iter().any(|output| output.name == name);
    let read = interface.reads.iter().any(|read| {
        tree.interface(read.interface).is_some_and(|reader| reader.outputs.iter().any(|output| output.name == name))
    });

    own || read
}

fn finding(unit: Option<&Value>, pointer: String, interface: &Interface<'_>, tree: &Tree<'_>) -> Option<Diagnostic> {
    let mint = unit?.get("mint")?.as_str()?;
    let output = referenced(mint, "outputs")?;

    (!reported(interface, tree, output)).then(|| {
        Diagnostic::new(
            Code::UnresolvedUnit,
            &format!("{pointer}/display/amount/mint"),
            format!("the amount takes its unit from the output `{output}`, which no read reports, so the wallet cannot name the unit before it plans"),
        )
        .help(format!(
            "name the mint by address, such as `11111111111111111111111111111111` for SOL, or add the output `{output}` to a read that the interface states"
        ))
    })
}

pub(super) fn findings(interface: &Interface<'_>, tree: &Tree<'_>) -> Vec<Diagnostic> {
    let inputs =
        interface.inputs.iter().filter_map(|input| finding(input.amount_unit(), input.pointer(), interface, tree));
    let outputs =
        interface.outputs.iter().filter_map(|output| finding(output.amount_unit(), output.pointer(), interface, tree));

    inputs.chain(outputs).collect()
}
