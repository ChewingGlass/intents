//! The Squads v4 layouts that `squads-builder` owns (`DESIGN.md`, 4.7.1). A vault transaction stores
//! its instructions in Squads' compact message. The builder writes and reads it onchain, and
//! `intents-squads` writes it for the transactions that tests and the CLI send, so the two cannot
//! write different bytes.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod compact;

pub use compact::{
    execute_order, squads_message, squads_message_with_tables, LookupTable, SquadsMessage, SquadsMessageError,
    TableMessage,
};
