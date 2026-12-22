#[cfg(not(target_os = "solana"))]
use core::fmt;

use pinocchio::error::ProgramError;

/// The custom error codes of the library, as a builder returns them.
const ERROR_BASE: u32 = 0x5d1b_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// In staged mode the last account must be scratch: a writable signer that the builder owns.
    NoScratch,
    /// The result is larger than scratch or the result account, or than the 1,024 bytes of return
    /// data in executed mode.
    TooLarge,
    /// The caller passed other accounts than the ones that `require_accounts` names.
    WrongAccounts,
    /// In executed mode, the caller did not pass an account that `require_accounts` names.
    MissingAccounts,
    /// The builder added an instruction after it asked for accounts.
    AfterRequest,
    /// The builder refused in executed mode. In staged mode a refusal is a result, not an error.
    Refused,
    /// Scratch or the result account is borrowed elsewhere.
    ScratchBorrowed,
    /// In executed mode, a stated bump is missing, is not canonical, or was not used. In staged mode,
    /// the caller stated bumps.
    WrongBumps,
    /// In executed mode the last account must be the rent payer, and there is no account.
    NoRentPayer,
    /// An instruction names the rent payer in a meta that `Meta::rent_payer` did not make.
    PayerOutsideFunderSlot,
    /// The runtime did not give the rent sysvar, which sets the lamports of a funded create.
    NoRentSysvar,
}

impl BuildError {
    fn offset(self) -> u32 {
        match self {
            Self::NoScratch => 0,
            Self::TooLarge => 1,
            Self::WrongAccounts => 2,
            Self::MissingAccounts => 3,
            Self::AfterRequest => 4,
            Self::Refused => 5,
            Self::ScratchBorrowed => 6,
            Self::WrongBumps => 7,
            Self::NoRentPayer => 8,
            Self::PayerOutsideFunderSlot => 9,
            Self::NoRentSysvar => 10,
        }
    }
}

impl From<BuildError> for ProgramError {
    fn from(error: BuildError) -> Self {
        ProgramError::Custom(ERROR_BASE.saturating_add(error.offset()))
    }
}

#[cfg(not(target_os = "solana"))]
impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::NoScratch => "the last account is not a scratch account that the builder owns and that signs",
            Self::TooLarge => "the result does not fit scratch, the result account, or return data",
            Self::WrongAccounts => "the caller passed other accounts than the builder asked for",
            Self::MissingAccounts => "the caller did not pass an account that the builder needs",
            Self::AfterRequest => "the builder added an instruction after it asked for accounts",
            Self::Refused => "the builder refused",
            Self::ScratchBorrowed => "scratch or the result account is borrowed",
            Self::WrongBumps => "the stated bumps are not the canonical bumps of the builder's program addresses",
            Self::NoRentPayer => "the caller passed no rent payer after the builder's accounts",
            Self::PayerOutsideFunderSlot => "an instruction names the rent payer that the builder did not place",
            Self::NoRentSysvar => "the runtime did not give the rent sysvar",
        };

        f.write_str(text)
    }
}
