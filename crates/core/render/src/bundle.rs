//! The text of one `execute` bundle: the part of each step, the rent and relay lines, and the
//! validity window. The registry renders it on chain, and each client renders it off chain.

use alloc::string::String;

use intents_spec::Address;

use crate::{base58, flow_text, rent_line, sol, MessagePart, RenderError};

/// The text of one step of a bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepText<'a> {
    pub part: &'a MessagePart,
    /// The payer's label or address, when the principal pays the step's rent.
    pub rent: Option<RentLine<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RentLine<'a> {
    pub lamports: u64,
    pub payer: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayLine<'a> {
    pub lamports: u64,
    pub recipient: &'a Address,
}

/// `Relay: <SOL> SOL to <recipient>`. The relay fee is outside the intent, but inside the owner's
/// signature.
pub fn relay_line(lamports: u64, recipient: &Address) -> String {
    ["Relay: ", &sol(lamports), " SOL to ", &base58(recipient)].concat()
}

/// `window` is `MessageWindow::text()`.
///
/// A bundle with no step is a relayed cancel, so its text is only the relay line. The verifier
/// writes the cancel words around it. A bundle with no step and no relay fee fails.
pub fn bundle_text(steps: &[StepText<'_>], relay: Option<RelayLine<'_>>, window: &str) -> Result<String, RenderError> {
    let relay = relay.map(|relay| relay_line(relay.lamports, relay.recipient));

    match (steps, relay) {
        ([], relay) => relay.ok_or(RenderError::BadTemplate),
        ([step], relay) => {
            let rent = step.rent.map(|rent| rent_line(rent.lamports, rent.payer));

            Ok([&step.part.text(), "\n\n", &line_block(rent), &line_block(relay), window].concat())
        }
        (steps, relay) => Ok(flow_text(steps, &line_block(relay), window)),
    }
}

/// The line and its line break, or nothing.
fn line_block(line: Option<String>) -> String {
    line.map(|line| [line.as_str(), "\n"].concat()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use alloc::format;
    use alloc::vec::Vec;

    use intents_spec::{MessageAge, MessageWindow, Now, StatedTimes, UnixSeconds};
    use proptest::prelude::*;

    use super::*;

    const WINDOW: &str = "Valid: until 00:01:00 UTC";
    const RECIPIENT: Address = Address([3; 32]);

    fn part(text: &str) -> MessagePart {
        let (implementation, outcome) = text.split_once("\n\n").unwrap();

        MessagePart::of(implementation, outcome, "")
    }

    fn step(part: &MessagePart) -> StepText<'_> {
        StepText { part, rent: None }
    }

    #[test]
    fn one_step_is_the_unpaid_single_intent_text() {
        let window = MessageWindow::new(
            StatedTimes { issued_at: UnixSeconds(100), expires_at: UnixSeconds(160) },
            Now(UnixSeconds(120)),
            MessageAge::DEFAULT,
        )
        .unwrap()
        .text();
        let text = "org/transfer@1.0.0\n\ntransfer 1 SOL to Bob";
        let no_rent = String::new();
        let unpaid_single_intent_text = [text, "\n\n", &no_rent, &window].concat();

        assert_eq!(bundle_text(&[step(&part(text))], None, &window), Ok(unpaid_single_intent_text));
    }

    #[test]
    fn one_step_puts_the_rent_line_then_the_relay_line_before_the_window() {
        let transfer = part("org/transfer@1.0.0\n\ntransfer 1 SOL to Bob");
        let rented = StepText { part: &transfer, rent: Some(RentLine { lamports: 2_039_280, payer: "vault" }) };
        let relay = RelayLine { lamports: 5_000, recipient: &RECIPIENT };
        let recipient = base58(&RECIPIENT);

        assert_eq!(
            bundle_text(&[rented], Some(relay), WINDOW),
            Ok(format!("org/transfer@1.0.0\n\ntransfer 1 SOL to Bob\n\nRent: up to 0.00203928 SOL from vault\nRelay: 0.000005 SOL to {recipient}\n{WINDOW}"))
        );
    }

    #[test]
    fn a_flow_puts_the_relay_line_before_the_window() {
        let [transfer, swap] =
            ["org/transfer@1.0.0\n\ntransfer 1 SOL to Bob", "org/swap@1.0.0\n\nswap 2 SOL"].map(part);
        let rented = StepText { part: &swap, rent: Some(RentLine { lamports: 100_000_000, payer: "Bob" }) };
        let steps = [step(&transfer), rented];
        let relay = RelayLine { lamports: 5_000, recipient: &RECIPIENT };
        let recipient = base58(&RECIPIENT);

        assert_eq!(
            bundle_text(&steps, Some(relay), WINDOW),
            Ok(format!("Flow\norg/transfer@1.0.0\n  1. > transfer 1 SOL to Bob\norg/swap@1.0.0\n  2. > swap 2 SOL\n    Rent: up to 0.1 SOL from Bob\n\nRelay: 0.000005 SOL to {recipient}\n{WINDOW}"))
        );
    }

    #[test]
    fn an_unpaid_flow_ends_at_its_window() {
        let parts = ["org/a@1.0.0\n\nfirst", "org/b@1.0.0\n\nsecond"].map(part);
        let steps = parts.each_ref().map(step);
        let text = "Flow\norg/a@1.0.0\n  1. > first\norg/b@1.0.0\n  2. > second\n\nValid: until 00:01:00 UTC";

        assert_eq!(bundle_text(&steps, None, WINDOW), Ok(text.into()));
    }

    #[test]
    fn zero_steps_render_only_the_relay_line() {
        let relay = RelayLine { lamports: 5_000, recipient: &RECIPIENT };

        assert_eq!(bundle_text(&[], Some(relay), WINDOW), Ok(relay_line(5_000, &RECIPIENT)));
        assert_eq!(bundle_text(&[], None, WINDOW), Err(RenderError::BadTemplate));
    }

    /// Each fragment that a step puts in the text: its implementation line when the step before
    /// names another one, then each outcome line, then the rent line.
    fn fragments(steps: &[StepText<'_>]) -> Vec<String> {
        let mut previous_implementation = None;

        steps
            .iter()
            .flat_map(|step| {
                let (implementation, outcome) = (step.part.implementation.as_str(), step.part.outcome.as_str());
                let new_implementation = previous_implementation.replace(implementation) != Some(implementation);
                let rent = step.rent.map(|rent| rent_line(rent.lamports, rent.payer));

                new_implementation
                    .then(|| String::from(implementation))
                    .into_iter()
                    .chain(outcome.split('\n').map(String::from))
                    .chain(rent)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    prop_compose! {
        fn arbitrary_part()(implementation in "org/[abc]@1\\.0\\.0", lines in prop::collection::vec("[a-z]{1,6}( [a-z0-9]{1,6}){0,2}", 1..3)) -> MessagePart {
            MessagePart::of(&implementation, &format!("swap {}", lines.join("\n")), "")
        }
    }

    proptest! {
        #[test]
        fn the_bundle_text_holds_each_step_in_order(
            parts in prop::collection::vec((arbitrary_part(), any::<Option<u32>>()), 1..5),
            relay in any::<Option<u32>>(),
        ) {
            let steps: Vec<StepText<'_>> = parts
                .iter()
                .map(|(part, rent)| StepText { part, rent: rent.map(|lamports| RentLine { lamports: lamports.into(), payer: "Bob" }) })
                .collect();
            let relay = relay.map(|lamports| RelayLine { lamports: lamports.into(), recipient: &RECIPIENT });
            let text = bundle_text(&steps, relay, WINDOW).unwrap();

            let mut rest = text.as_str();
            for fragment in fragments(&steps) {
                let at = rest.find(fragment.as_str());
                prop_assert!(at.is_some(), "{fragment:?} is not in order in {text:?}");
                rest = rest.get(at.unwrap_or_default().saturating_add(fragment.len())..).unwrap_or_default();
            }

            prop_assert!(text.ends_with(WINDOW));
        }
    }
}
