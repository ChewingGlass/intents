//! The text of one `execute` bundle: the part of each step, the rent and relay lines, and the
//! validity window. The registry renders it on chain, and each client renders it off chain.

use alloc::string::String;
use alloc::vec::Vec;

use intents_spec::{Address, MessageWindow};

use crate::intent::{push_rent_line, push_sol};
use crate::template::push_count;
use crate::{MessagePart, RenderError};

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
    let mut out = Vec::new();
    push_relay_line(&mut out, lamports, recipient);

    String::from_utf8(out).unwrap_or_default()
}

/// [`relay_line`] at the end of `out`.
fn push_relay_line(out: &mut Vec<u8>, lamports: u64, recipient: &Address) {
    out.extend_from_slice(b"Relay: ");
    push_sol(out, lamports);
    out.extend_from_slice(b" SOL to ");
    out.extend_from_slice(intents_base58::encode_32(&recipient.0).as_bytes());
}

/// A bundle with no step is a relayed cancel, so its text is only the relay line. The verifier
/// writes the cancel words around it. A bundle with no step and no relay fee fails.
pub fn bundle_text(
    steps: &[StepText<'_>],
    relay: Option<RelayLine<'_>>,
    window: MessageWindow,
) -> Result<String, RenderError> {
    let mut out = Vec::new();
    let mut bundle = BundleText::start(steps.len());

    for step in steps {
        let body = bundle.start_step(step.part.implementation.as_bytes(), &mut out);
        out.extend_from_slice(&step.part.body());
        bundle.end_step(body, step.rent, &mut out);
    }

    bundle.finish(relay, window, &mut out)?;

    String::from_utf8(out).map_err(|_| RenderError::UnsafeText)
}

/// Writes a bundle's text one step at a time, so a caller renders each step's body straight into
/// the text. One step prints as its part. Two or more print as a flow. Each step starts a line with
/// its number from 1 and its implementation, and a chained input names its source by that number.
/// Every other line of the step starts with [`FLOW_INDENT`], so only a heading starts at column 0.
pub struct BundleText {
    flow: bool,
    steps: usize,
}

/// The indent of each line of a flow's step after its heading. It stays three spaces from step 10
/// on, because no heading starts with a space.
const FLOW_INDENT: &[u8] = b"\n   ";

impl BundleText {
    pub fn start(steps: usize) -> Self {
        Self { flow: steps > 1, steps: 0 }
    }

    /// Writes the step's heading, and returns where its body starts.
    pub fn start_step(&mut self, implementation: &[u8], out: &mut Vec<u8>) -> usize {
        self.steps = self.steps.saturating_add(1);

        if !self.flow {
            out.extend_from_slice(implementation);
            out.extend_from_slice(b"\n\n");

            return out.len();
        }

        push_count(out, self.steps);
        out.extend_from_slice(b". ");
        out.extend_from_slice(implementation);
        out.extend_from_slice(FLOW_INDENT);

        out.len()
    }

    /// Ends the step whose body starts at `body`. A flow indents each later line of the body. Then
    /// the rent line, when the principal pays the step's rent.
    pub fn end_step(&self, body: usize, rent: Option<RentLine<'_>>, out: &mut Vec<u8>) {
        if !self.flow {
            out.extend_from_slice(b"\n\n");

            if let Some(rent) = rent {
                push_rent_line(out, rent.lamports, Some(rent.payer));
                out.push(b'\n');
            }

            return;
        }

        let written = out.split_off(body);
        for (at, line) in written.split(|byte| *byte == b'\n').enumerate() {
            if at > 0 {
                out.extend_from_slice(FLOW_INDENT);
            }

            out.extend_from_slice(line);
        }

        if let Some(rent) = rent {
            out.extend_from_slice(FLOW_INDENT);
            push_rent_line(out, rent.lamports, Some(rent.payer));
        }

        out.push(b'\n');
    }

    /// The relay line and the window after the last step.
    pub fn finish(
        self,
        relay: Option<RelayLine<'_>>,
        window: MessageWindow,
        out: &mut Vec<u8>,
    ) -> Result<(), RenderError> {
        match (self.steps, relay) {
            (0, None) => return Err(RenderError::BadTemplate),
            (0, Some(relay)) => push_relay_line(out, relay.lamports, relay.recipient),
            (_, relay) => {
                if self.flow {
                    out.push(b'\n');
                }

                if let Some(relay) = relay {
                    push_relay_line(out, relay.lamports, relay.recipient);
                    out.push(b'\n');
                }

                window.write_text(out);
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloc::format;
    use alloc::vec::Vec;

    use intents_spec::{MessageAge, MessageWindow, Now, StatedTimes, UnixSeconds};
    use proptest::prelude::*;

    use super::*;
    use crate::{base58, rent_line};

    const WINDOW: &str = "Valid: until 00:01:00 UTC";
    const RECIPIENT: Address = Address([3; 32]);

    /// The window that prints as `WINDOW`.
    fn window() -> MessageWindow {
        let stated = StatedTimes { issued_at: UnixSeconds(0), expires_at: UnixSeconds(60) };

        MessageWindow::new(stated, Now(UnixSeconds(0)), MessageAge::DEFAULT).unwrap()
    }

    fn part(text: &str) -> MessagePart {
        let (implementation, outcome) = text.split_once("\n\n").unwrap();

        MessagePart::of(implementation, outcome, "")
    }

    fn step(part: &MessagePart) -> StepText<'_> {
        StepText { part, rent: None }
    }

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
            bundle_text(&steps, None, window()),
            Ok(format!("1. org/transfer@1.0.0\n   transfer 1 SOL from {signer} to Bob\n2. org/transfer@1.0.0\n   transfer 3 SOL from Alice to Bob\n   Rent: up to 0.1 SOL from Bob\n\n{WINDOW}"))
        );
    }

    #[test]
    fn a_flow_keeps_the_reference_of_a_chained_input() {
        let parts = ["transfer 1 SOL from Alice to Bob", "transfer {step 1 received} SOL from Alice to Bob"];
        let parts = parts.map(|outcome| transfer(outcome.into()));

        assert_eq!(
            bundle_text(&parts.each_ref().map(step), None, window()),
            Ok(format!("1. org/transfer@1.0.0\n   transfer 1 SOL from Alice to Bob\n2. org/transfer@1.0.0\n   transfer {{step 1 received}} SOL from Alice to Bob\n\n{WINDOW}"))
        );
    }

    #[test]
    fn a_flow_indents_the_details_under_their_outcome() {
        let earn = MessagePart::of("org/earn@1.0.0", "earn 1 SOL", "Checked: guarantees, programs\nBuilder: x");
        let second = MessagePart::of("org/b@1.0.0", "second", "");

        assert_eq!(
            bundle_text(&[step(&earn), step(&second)], None, window()),
            Ok(format!("1. org/earn@1.0.0\n   earn 1 SOL\n   \n   Checked: guarantees, programs\n   Builder: x\n2. org/b@1.0.0\n   second\n\n{WINDOW}"))
        );
    }

    #[test]
    fn each_step_of_a_flow_names_its_implementation() {
        let parts = ["first", "second"].map(|outcome| MessagePart::of("org/a@1.0.0", outcome, ""));
        let other = MessagePart::of("org/b@1.0.0", "third", "");
        let steps = [&parts[0], &parts[1], &other].map(|part| StepText { part, rent: None });

        assert_eq!(
            bundle_text(&steps, None, window()),
            Ok(format!("1. org/a@1.0.0\n   first\n2. org/a@1.0.0\n   second\n3. org/b@1.0.0\n   third\n\n{WINDOW}"))
        );
    }

    #[test]
    fn a_body_line_cannot_start_a_step_heading() {
        let forged = MessagePart::of("org/a@1.0.0", "first\n2. org/evil@1.0.0", "");
        let second = MessagePart::of("org/b@1.0.0", "second", "");

        assert_eq!(
            bundle_text(&[step(&forged), step(&second)], None, window()),
            Ok(format!("1. org/a@1.0.0\n   first\n   2. org/evil@1.0.0\n2. org/b@1.0.0\n   second\n\n{WINDOW}"))
        );
    }

    #[test]
    fn steps_from_ten_keep_the_three_space_indent() {
        let parts: Vec<MessagePart> = (0..10).map(|_| MessagePart::of("org/a@1.0.0", "go", "")).collect();
        let steps: Vec<StepText<'_>> = parts.iter().map(step).collect();
        let text = bundle_text(&steps, None, window()).unwrap();

        assert!(text.contains("\n9. org/a@1.0.0\n   go\n10. org/a@1.0.0\n   go\n\n"), "{text}");
    }

    #[test]
    fn one_step_is_the_unpaid_single_intent_text() {
        let window = MessageWindow::new(
            StatedTimes { issued_at: UnixSeconds(100), expires_at: UnixSeconds(160) },
            Now(UnixSeconds(120)),
            MessageAge::DEFAULT,
        )
        .unwrap();
        let text = "org/transfer@1.0.0\n\ntransfer 1 SOL to Bob";
        let no_rent = String::new();
        let unpaid_single_intent_text = [text, "\n\n", &no_rent, "Valid: until 00:02:40 UTC"].concat();

        assert_eq!(bundle_text(&[step(&part(text))], None, window), Ok(unpaid_single_intent_text));
    }

    #[test]
    fn one_step_puts_the_rent_line_then_the_relay_line_before_the_window() {
        let transfer = part("org/transfer@1.0.0\n\ntransfer 1 SOL to Bob");
        let rented = StepText { part: &transfer, rent: Some(RentLine { lamports: 2_039_280, payer: "vault" }) };
        let relay = RelayLine { lamports: 5_000, recipient: &RECIPIENT };
        let recipient = base58(&RECIPIENT);

        assert_eq!(
            bundle_text(&[rented], Some(relay), window()),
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
            bundle_text(&steps, Some(relay), window()),
            Ok(format!("1. org/transfer@1.0.0\n   transfer 1 SOL to Bob\n2. org/swap@1.0.0\n   swap 2 SOL\n   Rent: up to 0.1 SOL from Bob\n\nRelay: 0.000005 SOL to {recipient}\n{WINDOW}"))
        );
    }

    #[test]
    fn an_unpaid_flow_ends_at_its_window() {
        let parts = ["org/a@1.0.0\n\nfirst", "org/b@1.0.0\n\nsecond"].map(part);
        let steps = parts.each_ref().map(step);
        let text = "1. org/a@1.0.0\n   first\n2. org/b@1.0.0\n   second\n\nValid: until 00:01:00 UTC";

        assert_eq!(bundle_text(&steps, None, window()), Ok(text.into()));
    }

    #[test]
    fn zero_steps_render_only_the_relay_line() {
        let relay = RelayLine { lamports: 5_000, recipient: &RECIPIENT };

        assert_eq!(bundle_text(&[], Some(relay), window()), Ok(relay_line(5_000, &RECIPIENT)));
        assert_eq!(bundle_text(&[], None, window()), Err(RenderError::BadTemplate));
    }

    /// Each fragment that a step puts in the text: its implementation, then each outcome line,
    /// then the rent line.
    fn fragments(steps: &[StepText<'_>]) -> Vec<String> {
        steps
            .iter()
            .flat_map(|step| {
                let rent = step.rent.map(|rent| rent_line(rent.lamports, rent.payer));

                core::iter::once(step.part.implementation.clone())
                    .chain(step.part.outcome.split('\n').map(String::from))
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
            let text = bundle_text(&steps, relay, window()).unwrap();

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
