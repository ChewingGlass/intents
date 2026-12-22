//! The text of one `execute` bundle: the part of each step, the rent and relay lines, and the
//! validity window. The registry renders it on chain, and each client renders it off chain.

use alloc::string::String;

use intents_spec::Address;

use crate::{base58, rent_line, sol, AtomicFlowText, RenderError};

/// The text of one step of a bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepText<'a> {
    /// The intent's part: the implementation line, a blank line, the outcome.
    pub part: &'a str,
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

impl RentLine<'_> {
    /// `Rent: up to <SOL> SOL from <payer>` and a line break.
    pub fn block(&self) -> String {
        [rent_line(self.lamports, self.payer).as_str(), "\n"].concat()
    }
}

impl StepText<'_> {
    /// The text of a bundle of this one step, which `AtomicFlowText` also reads. `relay_block` is
    /// the relay line with its line break, or empty.
    fn single(&self, relay_block: &str, window: &str) -> String {
        let rent_block = self.rent.map(|rent| rent.block()).unwrap_or_default();

        [self.part, "\n\n", &rent_block, relay_block, window].concat()
    }
}

/// `Relay: <SOL> SOL to <recipient>`. The relay fee is outside the intent, but inside the owner's
/// signature.
pub fn relay_line(lamports: u64, recipient: &Address) -> String {
    ["Relay: ", &sol(lamports), " SOL to ", &base58(recipient)].concat()
}

/// `signer` is the address that `AtomicFlowText` elides. `window` is `MessageWindow::text()`.
///
/// A bundle with no step is a relayed cancel, so its text is only the relay line. The verifier
/// writes the cancel words around it. A bundle with no step and no relay fee fails.
pub fn bundle_text(
    signer: &Address,
    steps: &[StepText<'_>],
    relay: Option<RelayLine<'_>>,
    window: &str,
) -> Result<String, RenderError> {
    let relay = relay.map(|relay| relay_line(relay.lamports, relay.recipient));

    match (steps, relay) {
        ([], Some(relay)) => Ok(relay),
        ([], None) => Err(RenderError::BadTemplate),
        ([step], relay) => Ok(step.single(&relay_block(relay), window)),
        (steps, relay) => {
            let mut flow = AtomicFlowText::new(signer);
            for step in steps {
                flow.push(&step.single("", window))?;
            }

            Ok(flow.finish_with_relay(&relay_block(relay)))
        }
    }
}

fn relay_block(relay: Option<String>) -> String {
    relay.map(|line| [line.as_str(), "\n"].concat()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use alloc::format;
    use alloc::vec::Vec;

    use intents_spec::{MessageAge, MessageWindow};
    use proptest::prelude::*;

    use super::*;

    const WINDOW: &str = "Valid: until 00:01:00 UTC";
    const SIGNER: Address = Address([1; 32]);
    const RECIPIENT: Address = Address([3; 32]);

    fn step(part: &str) -> StepText<'_> {
        StepText { part, rent: None }
    }

    #[test]
    fn one_step_is_the_unpaid_single_intent_text() {
        let window = MessageWindow::new(100, 160, 120, MessageAge::DEFAULT).unwrap().text();
        let part = "org/transfer@1.0.0\n\ntransfer 1 SOL to Bob";
        let no_rent = String::new();
        let unpaid_single_intent_text = [part, "\n\n", &no_rent, &window].concat();

        assert_eq!(bundle_text(&SIGNER, &[step(part)], None, &window), Ok(unpaid_single_intent_text));
    }

    #[test]
    fn one_step_puts_the_rent_line_then_the_relay_line_before_the_window() {
        let rented = StepText {
            part: "org/transfer@1.0.0\n\ntransfer 1 SOL to Bob",
            rent: Some(RentLine { lamports: 2_039_280, payer: "vault" }),
        };
        let relay = RelayLine { lamports: 5_000, recipient: &RECIPIENT };
        let recipient = base58(&RECIPIENT);

        assert_eq!(
            bundle_text(&SIGNER, &[rented], Some(relay), WINDOW),
            Ok(format!("org/transfer@1.0.0\n\ntransfer 1 SOL to Bob\n\nRent: up to 0.00203928 SOL from vault\nRelay: 0.000005 SOL to {recipient}\n{WINDOW}"))
        );
    }

    #[test]
    fn a_flow_puts_the_relay_line_before_the_window() {
        let rented = StepText {
            part: "org/swap@1.0.0\n\nswap 2 SOL",
            rent: Some(RentLine { lamports: 100_000_000, payer: "Bob" }),
        };
        let steps = [step("org/transfer@1.0.0\n\ntransfer 1 SOL to Bob"), rented];
        let relay = RelayLine { lamports: 5_000, recipient: &RECIPIENT };
        let recipient = base58(&RECIPIENT);

        assert_eq!(
            bundle_text(&SIGNER, &steps, Some(relay), WINDOW),
            Ok(format!("Flow\norg/transfer@1.0.0\n  1. > transfer 1 SOL to Bob\norg/swap@1.0.0\n  2. > swap 2 SOL\n    Rent: up to 0.1 SOL from Bob\n\nRelay: 0.000005 SOL to {recipient}\n{WINDOW}"))
        );
    }

    #[test]
    fn an_unpaid_flow_is_the_atomic_flow_text() {
        let parts = ["org/a@1.0.0\n\nfirst", "org/b@1.0.0\n\nsecond"];
        let mut flow = AtomicFlowText::new(&SIGNER);
        for part in parts {
            flow.push(&format!("{part}\n\n{WINDOW}")).unwrap();
        }

        assert_eq!(bundle_text(&SIGNER, &parts.map(step), None, WINDOW), Ok(flow.finish()));
    }

    #[test]
    fn zero_steps_render_only_the_relay_line() {
        let relay = RelayLine { lamports: 5_000, recipient: &RECIPIENT };

        assert_eq!(bundle_text(&SIGNER, &[], Some(relay), WINDOW), Ok(relay_line(5_000, &RECIPIENT)));
        assert_eq!(bundle_text(&SIGNER, &[], None, WINDOW), Err(RenderError::BadTemplate));
    }

    /// Each fragment that a step puts in the text: its implementation line when the step before
    /// names another one, then each outcome line, then the rent line.
    fn fragments(steps: &[StepText<'_>]) -> Vec<String> {
        let mut previous_implementation = None;

        steps
            .iter()
            .flat_map(|step| {
                let (implementation, outcome) = step.part.split_once("\n\n").unwrap_or_default();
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
        fn arbitrary_part()(implementation in "org/[abc]@1\\.0\\.0", lines in prop::collection::vec("[a-z]{1,6}( [a-z0-9]{1,6}){0,2}", 1..3)) -> String {
            format!("{implementation}\n\nswap {}", lines.join("\n"))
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
            let text = bundle_text(&SIGNER, &steps, relay, WINDOW).unwrap();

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
