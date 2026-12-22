use alloc::{format, string::String};

use intents_spec::Address;

use crate::{base58, rent_line, RenderError, StepText};

/// The text of a bundle of two or more steps, each with its number from 1. A chained input names its
/// source by that number. `relay_block` is the relay line and its line break, or empty.
///
/// Consecutive steps share an implementation line only when their exact IDs agree.
pub(crate) fn flow_text(
    signer: &Address,
    steps: &[StepText<'_>],
    relay_block: &str,
    window: &str,
) -> Result<String, RenderError> {
    let signer_source = format!(" from {} to ", base58(signer));
    let mut text = String::from("Flow");
    let mut previous_implementation = "";

    for (step, number) in steps.iter().zip(1_usize..) {
        let (implementation, outcome) = step.part.split_once("\n\n").ok_or(RenderError::BadTemplate)?;
        if implementation.is_empty() || implementation.contains(char::is_whitespace) {
            return Err(RenderError::BadTemplate);
        }

        if implementation != previous_implementation {
            text.extend(["\n", implementation]);
            previous_implementation = implementation;
        }

        let outcome = numbered_outcome(outcome, &signer_source).replace('\n', "\n    ");
        text.push_str(&format!("\n  {number}. {outcome}"));
        if let Some(rent) = step.rent {
            text.extend(["\n    ", &rent_line(rent.lamports, rent.payer)]);
        }
    }

    Ok([text.as_str(), "\n\n", relay_block, window].concat())
}

/// A transfer from the signer drops its source. Each other outcome starts with `>`. The first ` to `
/// in a compact line fixes where the signer address goes. A quoted string can hold the source phrase,
/// so no quote comes before the source.
fn numbered_outcome(outcome: &str, signer_source: &str) -> String {
    let compact = outcome.split_once(signer_source).filter(|(before, _)| {
        outcome.starts_with("transfer ") && !before.contains(" to ") && !before.contains(['"', '\n'])
    });

    match compact {
        Some((before, after)) => [before, " to ", after].concat(),
        None => ["> ", outcome].concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RentLine;

    const SIGNER: Address = Address([1; 32]);
    const WINDOW: &str = "Valid: until 00:01:00 UTC";

    #[test]
    fn a_flow_makes_the_actual_signer_implicit_without_eliding_other_sources() {
        let from = base58(&SIGNER);
        let rent = Some(RentLine { lamports: 100_000_000, payer: "Bob" });
        let steps = [
            (format!("transfer 1 SOL from {from} to \"go to Bob\""), None),
            ("transfer 1 SOL from Alice to Bob".into(), None),
            (format!("transfer \"send to me\" from {from} to Bob"), None),
            ("transfer 1 SOL to Bob".into(), None),
            (format!("transfer 2 SOL from {from} to Bob"), rent),
            ("transfer 3 SOL from Alice to Bob".into(), rent),
        ];
        let steps = steps.map(|(outcome, rent)| (format!("org/transfer@1.0.0\n\n{outcome}"), rent));
        let steps = steps.each_ref().map(|(part, rent)| StepText { part, rent: *rent });

        assert_eq!(
            flow_text(&SIGNER, &steps, "", WINDOW),
            Ok(format!("Flow\norg/transfer@1.0.0\n  1. transfer 1 SOL to \"go to Bob\"\n  2. > transfer 1 SOL from Alice to Bob\n  3. > transfer \"send to me\" from {from} to Bob\n  4. > transfer 1 SOL to Bob\n  5. transfer 2 SOL to Bob\n    Rent: up to 0.1 SOL from Bob\n  6. > transfer 3 SOL from Alice to Bob\n    Rent: up to 0.1 SOL from Bob\n\nValid: until 00:01:00 UTC"))
        );
    }

    #[test]
    fn a_compact_line_keeps_the_reference_of_a_chained_input() {
        let amount = "{step 1 received}";
        let part = format!("org/transfer@1.0.0\n\ntransfer {amount} SOL from {} to Bob", base58(&SIGNER));

        assert_eq!(
            flow_text(&SIGNER, &[StepText { part: &part, rent: None }], "", WINDOW),
            Ok(format!("Flow\norg/transfer@1.0.0\n  1. transfer {amount} SOL to Bob\n\nValid: until 00:01:00 UTC"))
        );
    }

    #[test]
    fn a_flow_keeps_a_quoted_memo_that_names_the_signer_as_a_source() {
        let from = base58(&SIGNER);
        let memo = format!("\"rent from {from} to Bob\"");
        let flow = |outcome: String| {
            let part = format!("org/transfer@1.0.0\n\n{outcome}");

            flow_text(&SIGNER, &[StepText { part: &part, rent: None }], "", WINDOW)
        };
        let printed = |outcome: String| Ok(format!("Flow\norg/transfer@1.0.0\n  1. {outcome}\n\n{WINDOW}"));

        assert_eq!(
            flow(format!("transfer 1 SOL from {from} to Bob with memo {memo}")),
            printed(format!("transfer 1 SOL to Bob with memo {memo}"))
        );
        for full in [
            format!("transfer 1 SOL from Alice to Bob with memo {memo}"),
            format!("transfer with memo {memo} 1 SOL from {from} to Bob"),
        ] {
            assert_eq!(flow(full.clone()), printed(format!("> {full}")));
        }
    }

    #[test]
    fn a_flow_refuses_a_part_without_one_implementation_id() {
        for part in ["org/a@1.0.0", "\n\nfirst", "org/a @1.0.0\n\nfirst", "org/a@1.0.0\nfirst\n\nsecond"] {
            let flow = flow_text(&SIGNER, &[StepText { part, rent: None }], "", WINDOW);

            assert_eq!(flow, Err(RenderError::BadTemplate), "{part:?}");
        }
    }
}
