//! The builder ABI: what a builder instruction returns, in staged mode and in hashed mode. A builder
//! writes these layouts, and the service and `begin_intent` read them with the views.

mod compact;
mod indexed;
pub mod pin;
mod result;
mod section;
mod stated;
mod stored;

pub use indexed::{IndexedHeaderV1, IndexedInstruction, IndexedInstructions, IndexedMetaV1, PassedAccountIndex};

pub use compact::{CompactAddress, CompactInstruction, CompactSection, INLINE};
pub use result::{HashedReady, ReadyInstruction, ReadyInstructions};
#[cfg(not(target_os = "solana"))]
pub use result::{Ready, Refused, StagedResult};
pub use section::write_instruction;
pub use stated::StatedBuild;
pub use stored::{
    AccountMetaV1, HashedReadyV1, InstructionHeaderV1, MoreAccountsHeaderV1, ReadyHeaderV1, RefusedHeaderV1,
    ResultKind, ResultPointerV1, MAX_HASHED_TAIL, PAYER_RENT_PLACEHOLDER,
};
