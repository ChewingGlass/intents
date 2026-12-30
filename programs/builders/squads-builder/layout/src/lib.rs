//! The Squads v4 layouts that `squads-builder` owns (`DESIGN.md`, 4.7.1). A vault transaction stores
//! its instructions in Squads' compact message. The builder writes and reads it onchain, and
//! `intents-squads` writes it for the transactions that tests and the CLI send, so the two cannot
//! write different bytes. [`program`] holds the rest of Squads that both sides name.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod compact;
pub mod program;

pub use compact::{
    compile_squads_message, squads_message, CompiledMessage, LookupTable, SquadsMessage, SquadsMessageError,
};
