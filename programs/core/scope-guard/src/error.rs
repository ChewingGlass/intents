use anchor_lang::prelude::ProgramError;

/// The guard's refusals. Each one is a `ProgramError::Custom` code. Tests pin each code, because
/// clients read them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuardError {
    /// The intent has no live schedule, or its delay did not pass.
    Delay,
    /// The cooldown of the interface did not pass, or the counter has no free cooldown slot.
    Cooldown,
    /// The losses pass the limit of a mint, the mint has no rule, or the counter has no free debt slot.
    SpendLimit,
    /// A tracked account is of a kind that the guard cannot read the wallet's value in.
    Unmeasured,
}

impl GuardError {
    pub const fn code(self) -> u32 {
        match self {
            Self::Delay => 1,
            Self::Cooldown => 2,
            Self::SpendLimit => 3,
            Self::Unmeasured => 4,
        }
    }
}

impl From<GuardError> for ProgramError {
    fn from(error: GuardError) -> Self {
        ProgramError::Custom(error.code())
    }
}

#[cfg(test)]
mod tests {
    use super::GuardError;

    #[test]
    fn each_error_keeps_its_code() {
        let codes = [
            (GuardError::Delay, 1),
            (GuardError::Cooldown, 2),
            (GuardError::SpendLimit, 3),
            (GuardError::Unmeasured, 4),
        ];

        assert!(codes.iter().all(|(error, code)| error.code() == *code));
    }
}
