use solana_program_error::ProgramError;

/// The verifier's own failures. Each one is a `ProgramError::Custom` code. Tests pin each code,
/// because clients read them. A new error takes a new code, and never one of the retired codes 3 to 6
/// and 11.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VectorTextError {
    Paused,
    /// The owner's key did not sign the text of the transaction.
    WrongSignature,
    /// A text at a lane nonce writes the own label book of the wallet.
    LaneWritesOwnBook,
    /// An unpaid cancel with accounts after its signature inputs.
    CancelArguments,
    /// A cancel transaction with another `Advance`, or with a `Passthrough` that names the wallet.
    CancelNotAlone,
    /// The owner's signature does not cover the cancel text at the nonce that the cancel moves.
    CancelSignature,
    /// A direct op closes a Vector account that `Migrate` moved. The first key could create its address
    /// again and control its system wallet.
    MigratedClose,
    /// A pause starts before the verifier ran for `MIN_RUNNING_SECONDS` after the last pause.
    PauseTooSoon,
    /// The registry check returned no text of its own.
    NoRegistryText,
}

impl VectorTextError {
    pub const fn code(self) -> u32 {
        match self {
            Self::Paused => 1,
            Self::WrongSignature => 2,
            Self::LaneWritesOwnBook => 7,
            Self::CancelArguments => 8,
            Self::CancelNotAlone => 9,
            Self::CancelSignature => 10,
            Self::MigratedClose => 12,
            Self::PauseTooSoon => 13,
            Self::NoRegistryText => 14,
        }
    }
}

impl From<VectorTextError> for ProgramError {
    fn from(error: VectorTextError) -> Self {
        ProgramError::Custom(error.code())
    }
}

#[cfg(test)]
mod tests {
    use super::VectorTextError;

    #[test]
    fn each_error_keeps_its_code() {
        let codes = [
            (VectorTextError::Paused, 1),
            (VectorTextError::WrongSignature, 2),
            (VectorTextError::LaneWritesOwnBook, 7),
            (VectorTextError::CancelArguments, 8),
            (VectorTextError::CancelNotAlone, 9),
            (VectorTextError::CancelSignature, 10),
            (VectorTextError::MigratedClose, 12),
            (VectorTextError::PauseTooSoon, 13),
            (VectorTextError::NoRegistryText, 14),
        ];

        assert!(codes.iter().all(|(error, code)| error.code() == *code));
    }
}
