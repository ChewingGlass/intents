//! The stored accounts of the scope guard (`DESIGN.md`, 4.7.5): the rules of one scope and the state of
//! one wallet under it. Both are documents: a fixed part, then tables of entries that a program reads
//! and changes in place. The config holds only the rules that it has, so a scope with one cap stores
//! one rule. The counter keeps a slot for each rule that a config can hold, so a change of the rules
//! never resizes it. Only the scheduled actions after the counter document resize the counter.

mod codes;
mod config;
mod counter;
pub mod schedule;

pub use codes::{CallPhase, CloseAuthority, DebtSlot, MintMode, TokenKind, Unlisted};
pub use config::{
    added_timing_problem, rules_problem, Cap, GuardConfig, GuardConfigDoc, MintRuleV1, RulesProblem, TimingRuleV1,
    CANCEL_BY_VERSION_INTERFACE_KEY, CANCEL_SCHEDULE_INTERFACE_KEY, DEFENCE_INTERFACE_KEYS, DEFENCE_INTERFACE_NAMES,
    GUARD_CONFIG_VERSION, REMOVE_GUARD_INTERFACE_KEY, SCHEDULE_INTERFACE_KEY, SCHEDULE_V2_INTERFACE_KEY,
};
pub use counter::{DebtV1, GuardCounter, GuardCounterDoc, GuardCounterDocParts, HoldingV1, StampV1, GUARD_COUNTER_LEN};
