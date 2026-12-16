//! The interface: inputs, outputs, a display, and post conditions.

mod compat;
#[cfg(not(target_os = "solana"))]
mod hints;
mod intent_checks;
#[cfg(not(target_os = "solana"))]
mod keywords;
#[cfg(not(target_os = "solana"))]
mod rank;
mod sources;
mod validate;
mod view;
mod wire;
mod witnesses;

pub use compat::{check_minor_successor, CompatError};
pub use intent_checks::IntentCheckV1;
#[cfg(not(target_os = "solana"))]
pub use keywords::{check_keywords, display_verb, KeywordError, MAX_KEYWORD_LEN};
#[cfg(not(target_os = "solana"))]
pub use rank::{bound_rank, rank_faults, RankFault, RankFinding, RankedInput};
#[cfg(not(target_os = "solana"))]
pub use sources::{InputSource, InputSourceKind};
pub use sources::{InputSourceV1, InterfaceReadV1, ReadInputV1};
pub use view::{AmountUnit, Interface};
pub(crate) use wire::INPUT_OPTIONAL;
pub use wire::{
    InputKindV1, InputV1, InterfaceDocV1, InterfaceSuggestionsV1, LandedOutputV1, OutputV1, Rank, INTERFACE_READ,
    OUTPUT_KIND, OUTPUT_OPTIONAL,
};
pub use witnesses::WitnessSourceV1;
