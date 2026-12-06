//! The Squads v4 layouts that `squads-builder` owns (`DESIGN.md`, 4.7.1). A vault transaction stores
//! its instructions in Squads' compact message, and a proposal through the registry stores a check
//! before each segment of an intent's instructions. The builder writes and reads both onchain, and
//! `sdp-intents-squads` writes the compact message for the transactions that tests and the CLI send,
//! so the two cannot write different bytes.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod bound;
mod check;
mod compact;

pub use bound::{BoundIntent, BoundIntents};
pub use check::{
    BadStoredCheck, ExpandedCheck, StoredCheck, StoredSegment, ASSERTED, NO_EXPIRY, RENT_CAP, VERIFY_STORED_INTENT,
};
pub use compact::{
    execute_order, squads_message, squads_message_with_tables, LookupTable, SquadsMessage, SquadsMessageError,
    TableMessage,
};
