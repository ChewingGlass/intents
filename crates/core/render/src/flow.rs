use alloc::{format, string::String};

use intents_spec::Address;

use crate::{base58, RenderError};

/// The steps of a bundle of two or more, each with its number from 1. A chained input names its
/// source by that number.
///
/// Consecutive steps share an implementation line only when their exact IDs agree.
pub struct AtomicFlowText {
    text: String,
    steps: usize,
    implementation: String,
    window: String,
    signer_source: String,
}

impl AtomicFlowText {
    pub fn new(signer: &Address) -> Self {
        Self {
            text: String::from("Flow"),
            steps: 0,
            implementation: String::new(),
            window: String::new(),
            signer_source: format!(" from {} to ", base58(signer)),
        }
    }

    pub fn push(&mut self, step: &str) -> Result<(), RenderError> {
        let (head, window) = step.rsplit_once("\nValid: ").ok_or(RenderError::BadTemplate)?;
        let (body, rent) = match head.rsplit_once("\n\nRent: ") {
            Some((body, rent)) => (body, Some(rent)),
            None => (head.strip_suffix('\n').ok_or(RenderError::BadTemplate)?, None),
        };
        let (implementation, outcome) = body.split_once("\n\n").ok_or(RenderError::BadTemplate)?;

        if self.window.is_empty() {
            self.window.push_str(window);
        }

        if self.window != window || implementation.is_empty() || implementation.contains(char::is_whitespace) {
            return Err(RenderError::BadTemplate);
        }

        if self.implementation != implementation {
            self.text.push('\n');
            self.text.push_str(implementation);
            self.implementation.clear();
            self.implementation.push_str(implementation);
        }

        self.steps = self.steps.saturating_add(1);
        self.text.push_str(&format!("\n  {}. ", self.steps));

        // The first ` to ` in a compact line fixes where the signer address goes.
        let compact = if outcome.starts_with("transfer ") {
            outcome
                .split_once(&self.signer_source)
                .filter(|(before, _)| !before.contains(" to ") && !before.contains('\n'))
        } else {
            None
        };
        match compact {
            Some((before, after)) => {
                self.text.push_str(before);
                self.text.push_str(" to ");
                self.text.push_str(&after.replace('\n', "\n    "));
            }
            None => {
                self.text.push_str("> ");
                self.text.push_str(&outcome.replace('\n', "\n    "));
            }
        }

        if let Some(rent) = rent {
            self.text.push_str("\n    Rent: ");
            self.text.push_str(rent);
        }

        Ok(())
    }

    pub fn finish(self) -> String {
        self.finish_with_relay("")
    }

    /// The text with `relay_block`, the relay line and its line break, before the window.
    pub(crate) fn finish_with_relay(self, relay_block: &str) -> String {
        [self.text.as_str(), "\n\n", relay_block, "Valid: ", &self.window].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flow_makes_the_actual_signer_implicit_without_eliding_other_sources() {
        let signer = Address([1; 32]);
        let mut flow = AtomicFlowText::new(&signer);
        let from = base58(&signer);
        let step = |outcome| format!("org/transfer@1.0.0\n\n{outcome}\n\nValid: until 00:01:00 UTC");
        let rented = |outcome| {
            format!("org/transfer@1.0.0\n\n{outcome}\n\nRent: up to 0.1 SOL from Bob\nValid: until 00:01:00 UTC")
        };
        flow.push(&step(format!("transfer 1 SOL from {from} to \"go to Bob\""))).unwrap();
        flow.push(&step("transfer 1 SOL from Alice to Bob".into())).unwrap();
        flow.push(&step(format!("transfer \"send to me\" from {from} to Bob"))).unwrap();
        flow.push(&step("transfer 1 SOL to Bob".into())).unwrap();
        flow.push(&rented(format!("transfer 2 SOL from {from} to Bob"))).unwrap();
        flow.push(&rented("transfer 3 SOL from Alice to Bob".into())).unwrap();

        assert_eq!(
            flow.finish(),
            format!("Flow\norg/transfer@1.0.0\n  1. transfer 1 SOL to \"go to Bob\"\n  2. > transfer 1 SOL from Alice to Bob\n  3. > transfer \"send to me\" from {from} to Bob\n  4. > transfer 1 SOL to Bob\n  5. transfer 2 SOL to Bob\n    Rent: up to 0.1 SOL from Bob\n  6. > transfer 3 SOL from Alice to Bob\n    Rent: up to 0.1 SOL from Bob\n\nValid: until 00:01:00 UTC")
        );
    }

    #[test]
    fn a_compact_line_keeps_the_reference_of_a_chained_input() {
        let signer = Address([1; 32]);
        let mut flow = AtomicFlowText::new(&signer);
        let amount = "{step 1 received, at least 0.01}";
        let outcome = format!("transfer {amount} SOL from {} to Bob", base58(&signer));
        flow.push(&format!("org/transfer@1.0.0\n\n{outcome}\n\nValid: until 00:01:00 UTC")).unwrap();

        assert_eq!(
            flow.finish(),
            format!("Flow\norg/transfer@1.0.0\n  1. transfer {amount} SOL to Bob\n\nValid: until 00:01:00 UTC")
        );
    }

    #[test]
    fn a_flow_refuses_steps_with_different_windows() {
        let mut flow = AtomicFlowText::new(&Address([1; 32]));
        flow.push("org/a@1.0.0\n\nfirst\n\nValid: until 00:01:10 UTC").unwrap();

        assert_eq!(flow.push("org/b@1.0.0\n\nsecond\n\nValid: until 00:01:11 UTC"), Err(RenderError::BadTemplate));
    }
}
