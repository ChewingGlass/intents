//! The interface: inputs, outputs, a display, and post conditions.

mod compat;
mod intent_checks;
mod keywords;
mod sources;
mod validate;
mod view;
mod wire;
mod witnesses;

pub use compat::{check_minor_successor, CompatError};
pub use intent_checks::{IntentCheckV1, InterfaceIntentChecksV1};
pub use keywords::{check_keywords, display_verb, InterfaceKeywordsV1, KeywordError, MAX_KEYWORDS, MAX_KEYWORD_LEN};
pub use sources::{InputSource, InputSourceKind, InputSourceV1, InterfaceReadV1, InterfaceSourcesV1, ReadInputV1};
pub use view::{AmountUnit, Interface};
pub(crate) use wire::INPUT_OPTIONAL;
pub use wire::{
    InputKindV1, InputV1, InterfaceDocV1, InterfaceExtensionV1, InterfaceLandedV1, InterfaceSuggestionsV1,
    LandedOutputV1, OutputV1, Rank, INTERFACE_READ, INTERFACE_SETTLES_LATER, OUTPUT_KIND, OUTPUT_OPTIONAL,
};
pub use witnesses::{InterfaceWitnessesV1, WitnessSourceV1};
