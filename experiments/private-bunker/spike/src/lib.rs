//! The client side of the private Earn spike (`experiments/private-bunker/private-earn-spike.md`):
//! the ring program's instructions, a ring spend, an inner intent planned by the intents planner,
//! and a surfnet's RPC. The test in `tests/surfnet.rs` drives them. All of it builds only with the
//! `private-earn` feature.

#![cfg(feature = "private-earn")]

pub mod bunker;
pub mod inner;
pub mod program;
pub mod ring;
pub mod surfnet;

pub use surfnet::Rpc;

pub(crate) fn text(cause: impl core::fmt::Display) -> String {
    cause.to_string()
}
