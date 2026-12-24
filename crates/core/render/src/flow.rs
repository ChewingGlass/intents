use alloc::{format, string::String};

use crate::{rent_line, StepText};

/// The text of a bundle of two or more steps, each with its number from 1. A chained input names its
/// source by that number. `relay_block` is the relay line and its line break, or empty.
///
/// Consecutive steps share an implementation line only when their exact IDs agree.
pub(crate) fn flow_text(steps: &[StepText<'_>], relay_block: &str, window: &str) -> String {
    let mut text = String::from("Flow");
    let mut previous_implementation = "";

    for (step, number) in steps.iter().zip(1_usize..) {
        let implementation = step.part.implementation.as_str();
        if implementation != previous_implementation {
            text.extend(["\n", implementation]);
            previous_implementation = implementation;
        }

        let body = step.part.body().replace('\n', "\n    ");
        text.push_str(&format!("\n  {number}. > {body}"));
        if let Some(rent) = step.rent {
            text.extend(["\n    ", &rent_line(rent.lamports, rent.payer)]);
        }
    }

    [text.as_str(), "\n\n", relay_block, window].concat()
}

#[cfg(test)]
mod tests {
    use intents_spec::Address;

    use super::*;
    use crate::{base58, MessagePart, RentLine};

    const WINDOW: &str = "Valid: until 00:01:00 UTC";

    fn transfer(outcome: String) -> MessagePart {
        MessagePart::of("org/transfer@1.0.0", &outcome, "")
    }

    #[test]
    fn a_flow_prints_the_source_of_each_transfer() {
        let signer = base58(&Address([1; 32]));
        let rent = Some(RentLine { lamports: 100_000_000, payer: "Bob" });
        let parts = [format!("transfer 1 SOL from {signer} to Bob"), "transfer 3 SOL from Alice to Bob".into()];
        let parts = parts.map(transfer);
        let steps = [StepText { part: &parts[0], rent: None }, StepText { part: &parts[1], rent }];

        assert_eq!(
            flow_text(&steps, "", WINDOW),
            format!("Flow\norg/transfer@1.0.0\n  1. > transfer 1 SOL from {signer} to Bob\n  2. > transfer 3 SOL from Alice to Bob\n    Rent: up to 0.1 SOL from Bob\n\n{WINDOW}")
        );
    }

    #[test]
    fn a_flow_keeps_the_reference_of_a_chained_input() {
        let part = transfer("transfer {step 1 received} SOL from Alice to Bob".into());

        assert_eq!(
            flow_text(&[StepText { part: &part, rent: None }], "", WINDOW),
            format!("Flow\norg/transfer@1.0.0\n  1. > transfer {{step 1 received}} SOL from Alice to Bob\n\n{WINDOW}")
        );
    }

    #[test]
    fn a_flow_indents_the_details_under_their_outcome() {
        let part = MessagePart::of("org/earn@1.0.0", "earn 1 SOL", "Checked: guarantees, programs\nBuilder: x");

        assert_eq!(
            flow_text(&[StepText { part: &part, rent: None }], "", WINDOW),
            format!("Flow\norg/earn@1.0.0\n  1. > earn 1 SOL\n    \n    Checked: guarantees, programs\n    Builder: x\n\n{WINDOW}")
        );
    }

    #[test]
    fn steps_of_one_implementation_share_its_line() {
        let parts = ["first", "second"].map(|outcome| MessagePart::of("org/a@1.0.0", outcome, ""));
        let other = MessagePart::of("org/b@1.0.0", "third", "");
        let steps = [&parts[0], &parts[1], &other].map(|part| StepText { part, rent: None });

        assert_eq!(
            flow_text(&steps, "", WINDOW),
            format!("Flow\norg/a@1.0.0\n  1. > first\n  2. > second\norg/b@1.0.0\n  3. > third\n\n{WINDOW}")
        );
    }
}
