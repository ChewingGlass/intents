//! The value of an intent output (`DESIGN.md`, 4.7.1): what a stored transaction holds, and what
//! checks it when it runs. A vote's builder computes it from the stored transaction, and the
//! registry computes it from the witness. So a witness matches only when it names the instructions
//! and the intents that the stored checks verify.
//!
//! allow-verbose: a vote's builder, the registry and the planner each build these bytes.
//!
//! `form_hash` is the SHA-256 of the instructions in message form ([`crate::message_form`]). Each
//! value starts with its own tag byte, so values of two kinds never share a preimage:
//!
//! - nothing checks: `SHA-256(0 ‖ form_hash)`;
//! - one intent checks: `SHA-256(1 ‖ len ‖ intent ‖ form_hash)`;
//! - a flow checks, one step at each check: `SHA-256(2 ‖ steps ‖ form_hash)`, where `steps` starts
//!   as `SHA-256(3 ‖ len ‖ flow intent)` and each step makes it `SHA-256(4 ‖ steps ‖ len ‖ step)`.
//!
//! Each `len` is a `u32` in little-endian order. A step is as the flow's build holds it
//! (`sdp_intents_spec::builder::StepIntent::read_tagged`).

use solana_sha256_hasher::hashv;

use crate::EngineError;

const NOTHING: u8 = 0;
const INTENT: u8 = 1;
const FLOW: u8 = 2;
const FLOW_INTENT: u8 = 3;
const FLOW_STEP: u8 = 4;

/// What checks a stored transaction's instructions when it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckedBy<'a> {
    /// Nothing, such as a transaction from the Squads app.
    Nothing,
    /// One intent, which one check verifies.
    Intent(&'a [u8]),
    /// A flow's intent, and each step as the flow's build holds it, one check for each step.
    Flow { intent: &'a [u8], steps: &'a [&'a [u8]] },
}

/// The intent output of instructions whose message form hashes to `form_hash`, which `checked_by`
/// checks when they run.
pub fn intent_output(form_hash: &[u8; 32], checked_by: &CheckedBy<'_>) -> Result<[u8; 32], EngineError> {
    let len = |bytes: &[u8]| u32::try_from(bytes.len()).map(u32::to_le_bytes).map_err(|_| EngineError::BadEncoding);

    let output = match *checked_by {
        CheckedBy::Nothing => hashv(&[&[NOTHING], form_hash]),
        CheckedBy::Intent(intent) => hashv(&[&[INTENT], &len(intent)?, intent, form_hash]),
        CheckedBy::Flow { intent, steps } => {
            let first = hashv(&[&[FLOW_INTENT], &len(intent)?, intent]).to_bytes();
            let steps = steps.iter().try_fold(first, |digest, step| {
                Ok::<_, EngineError>(hashv(&[&[FLOW_STEP], &digest, &len(step)?, step]).to_bytes())
            })?;

            hashv(&[&[FLOW], &steps, form_hash])
        }
    };

    Ok(output.to_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORM: [u8; 32] = [7; 32];

    #[test]
    fn each_kind_and_each_intent_gives_another_output() {
        let outputs = [
            CheckedBy::Nothing,
            CheckedBy::Intent(&[1, 2]),
            CheckedBy::Intent(&[1, 3]),
            CheckedBy::Flow { intent: &[1, 2], steps: &[] },
            CheckedBy::Flow { intent: &[1, 2], steps: &[&[5]] },
            CheckedBy::Flow { intent: &[1, 2], steps: &[&[5], &[]] },
            CheckedBy::Flow { intent: &[1], steps: &[&[2, 5]] },
        ]
        .map(|checked_by| intent_output(&FORM, &checked_by).unwrap());

        for (at, output) in outputs.iter().enumerate() {
            assert!(outputs.iter().skip(at + 1).all(|other| other != output));
        }

        assert_ne!(intent_output(&[8; 32], &CheckedBy::Nothing).unwrap(), outputs[0]);
    }
}
