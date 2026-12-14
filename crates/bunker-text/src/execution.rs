//! The marker of a text from before the execution commitment was removed.

/// A text signed while owner texts stated a hash over the check, which no reader could review.
const COMMITMENT_LINE: &[u8] = b"Commitment v1: ";

/// Whether `suffix` is from a text that states `Commitment v1:`. Only history reads it, to render
/// such a text with the rules that it was signed under.
pub fn has_execution_commitment(suffix: &[u8]) -> bool {
    suffix.split(|byte| *byte == b'\n').any(|line| line.starts_with(COMMITMENT_LINE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_finds_a_text_that_states_a_commitment() {
        assert!(has_execution_commitment(b"\n\nNetwork: Devnet\nCommitment v1: 9SuGoDaC"));
        assert!(!has_execution_commitment(b"\n\nNetwork: Devnet\nNonce: 0-abc"));
    }
}
