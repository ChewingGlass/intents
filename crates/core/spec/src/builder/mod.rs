//! The builder ABI: what a builder instruction returns, in staged mode and under CPI. A builder
//! writes these layouts, and the service and the registry read them with the views.

mod compact;
mod indexed;
pub mod pin;
mod result;
mod section;
mod stated;
mod stored;

pub use indexed::{IndexedHeaderV1, IndexedInstruction, IndexedInstructions, IndexedMetaV1, PassedAccountIndex};

pub use compact::{CompactAddress, CompactInstruction, CompactSection, INLINE};
pub use result::{Built, BuiltAddress, HashedReady, ReadyInstruction, ReadyInstructions};
#[cfg(not(target_os = "solana"))]
pub use result::{Refused, StagedResult};
pub use section::write_instruction;
pub use stated::StatedBuild;
pub use stored::{
    AccountMetaV1, BuiltHeaderV1, HashedReadyV1, InstructionHeaderV1, MoreAccountsHeaderV1, RefusedHeaderV1,
    ResultKind, ResultPointerV1, MAX_HASHED_TAIL, PAYER_RENT_PLACEHOLDER,
};

/// The first seed of the result account, the PDA `["result", rent payer]` of the builder program.
pub const RESULT_SEED: &[u8] = b"result";

/// The data length of the result account. The builder allocates it once, and each build reuses it.
pub const RESULT_ACCOUNT_LEN: usize = 4_096;

#[cfg(test)]
mod tests {
    use super::{RESULT_ACCOUNT_LEN, RESULT_SEED};

    /// The builder library derives the account from the seed, and the registry tops it up for this
    /// length.
    #[test]
    fn the_result_account_is_pinned() {
        assert_eq!(RESULT_SEED, b"result");
        assert_eq!(RESULT_ACCOUNT_LEN, 4_096);
    }
}
