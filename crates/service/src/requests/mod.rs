//! HTTP request contracts. Protocol-defined values stay in their registry-defined form.
pub(crate) mod endpoints;
pub(crate) mod intents;
pub mod plan;
pub(crate) mod planning;
#[cfg(feature = "private-bunker")]
pub mod private_bunker;
pub(crate) mod wallets;
pub mod wire;
