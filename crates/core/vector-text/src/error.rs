use solana_program_error::ProgramError;

/// The verifier's own failures. Each one is a `ProgramError::Custom` code. Tests pin each code,
/// because clients read them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VectorTextError {
    Paused,
    /// The owner's key did not sign the text of the transaction.
    WrongSignature,
    /// A span account signs, but it is not the wallet, the rent payer or a new account.
    SignerNotNew,
    /// A span account's writable flag differs from the transaction, or is off where the passed span
    /// writes the account.
    WrongWritable,
    /// A text at a lane nonce writes the own label book of the wallet.
    LaneWritesOwnBook,
    /// A cancel with an `issued_at`, or with accounts after its signature inputs.
    CancelArguments,
    /// A cancel transaction with another `Advance`, or with a `Passthrough` that names the wallet.
    CancelNotAlone,
    /// The owner's signature does not cover the cancel text at the nonce that the cancel moves.
    CancelSignature,
    /// A relayed cancel of a wallet whose scope is shared, not editable, or guarded.
    CancelRelayScope,
    /// A span closes a Vector account that `Migrate` moved. The first key could create its address
    /// again and control its system wallet.
    MigratedClose,
}

impl VectorTextError {
    pub const fn code(self) -> u32 {
        match self {
            Self::Paused => 1,
            Self::WrongSignature => 2,
            Self::SignerNotNew => 5,
            Self::WrongWritable => 6,
            Self::LaneWritesOwnBook => 7,
            Self::CancelArguments => 8,
            Self::CancelNotAlone => 9,
            Self::CancelSignature => 10,
            Self::CancelRelayScope => 11,
            Self::MigratedClose => 12,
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
            (VectorTextError::SignerNotNew, 5),
            (VectorTextError::WrongWritable, 6),
            (VectorTextError::LaneWritesOwnBook, 7),
            (VectorTextError::CancelArguments, 8),
            (VectorTextError::CancelNotAlone, 9),
            (VectorTextError::CancelSignature, 10),
            (VectorTextError::CancelRelayScope, 11),
            (VectorTextError::MigratedClose, 12),
        ];

        assert!(codes.iter().all(|(error, code)| error.code() == *code));
    }
}
