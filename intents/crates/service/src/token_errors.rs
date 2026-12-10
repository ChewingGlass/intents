//! The errors of the Token and Token-2022 programs, worded for the person who signs. The codes and
//! names follow `TokenError` of `spl-token-interface`. The first 20 errors of Token-2022 are the
//! Token program's. A test pins the table against the error enums of both programs.

use sdp_intents_client::json::base58;
use sdp_intents_spec::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};

#[derive(Debug, PartialEq, Eq)]
pub struct TokenErrorText {
    pub name: &'static str,
    pub message: &'static str,
}

const fn text(name: &'static str, message: &'static str) -> TokenErrorText {
    TokenErrorText { name, message }
}

/// Indexed by the error code.
const ERRORS: [TokenErrorText; 20] = [
    text("NotRentExempt", "the account would hold less than its rent reserve"),
    text("InsufficientFunds", "the token account holds less than the amount"),
    text("InvalidMint", "the mint is not a valid mint"),
    text("MintMismatch", "the token account holds another mint"),
    text("OwnerMismatch", "the signer does not own the token account, or is not the authority of the mint"),
    text("FixedSupply", "the token has a fixed supply, so nobody can mint more of it"),
    text("AlreadyInUse", "the account is already in use"),
    text("InvalidNumberOfProvidedSigners", "the instruction has the wrong number of signers"),
    text("InvalidNumberOfRequiredSigners", "the instruction requires the wrong number of signers"),
    text("UninitializedState", "the account is not initialized"),
    text("NativeNotSupported", "the instruction does not take native SOL"),
    text("NonNativeHasBalance", "the token account holds tokens, so it cannot be closed"),
    text("InvalidInstruction", "the instruction is not valid"),
    text("InvalidState", "the account cannot do this in its current state"),
    text("Overflow", "the amount is too large"),
    text("AuthorityTypeNotSupported", "the account has no authority of this type"),
    text("MintCannotFreeze", "the mint cannot freeze accounts"),
    text("AccountFrozen", "the token account is frozen"),
    text("MintDecimalsMismatch", "the decimals are not the decimals of the mint"),
    text("NonNativeNotSupported", "the instruction takes only native SOL"),
];

/// The error of a token program's own failure line in a simulation's logs.
pub fn token_refusal(logs: &[String]) -> Option<&'static TokenErrorText> {
    let failed = |program| format!("Program {} failed: custom program error: 0x", base58(program));
    let prefixes = [failed(&TOKEN_PROGRAM), failed(&TOKEN_2022_PROGRAM)];

    logs.iter()
        .find_map(|line| prefixes.iter().find_map(|prefix| line.strip_prefix(prefix.as_str())))
        .and_then(|code| u32::from_str_radix(code, 16).ok())
        .and_then(|code| ERRORS.get(usize::try_from(code).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_counts_only_a_token_programs_failure_line() {
        let logs = |program: &str| vec![format!("Program {program} failed: custom program error: 0x4")];

        assert_eq!(token_refusal(&logs(&base58(&TOKEN_PROGRAM))).map(|error| error.name), Some("OwnerMismatch"));
        assert_eq!(token_refusal(&logs(&base58(&TOKEN_2022_PROGRAM))).map(|error| error.name), Some("OwnerMismatch"));
        assert_eq!(token_refusal(&logs("BunkEknzYbuj2hSwqbLbcpMdF5WuaMqUfQXqmCjqheeC")), None);
    }

    #[test]
    #[allow(clippy::use_debug, reason = "the derived Debug of an error enum writes the variant name")]
    fn the_table_holds_the_codes_of_both_token_programs() {
        for (code, error) in (0u32..).zip(&ERRORS) {
            let token = spl_token_interface::error::TokenError::try_from(code).map(|found| format!("{found:?}"));
            let token_2022 =
                spl_token_2022_interface::error::TokenError::try_from(code).map(|found| format!("{found:?}"));

            assert_eq!(token.as_deref(), Ok(error.name), "Token error {code}");
            assert_eq!(token_2022.as_deref(), Ok(error.name), "Token-2022 error {code}");
        }

        let past_the_table = u32::try_from(ERRORS.len()).unwrap();
        assert!(spl_token_interface::error::TokenError::try_from(past_the_table).is_err());
    }
}
