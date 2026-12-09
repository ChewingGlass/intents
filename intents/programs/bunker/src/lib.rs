//! The owner signs readable intent text. The vault PDA holds the funds.
//! Compact execution asks the registry to reconstruct that text and verify the signature.
//! The signed suffix binds a lane's nonce, validity window, rent cap, and optional relay payment.
//! Texts on different lanes land in any order. A signed cancel stops one lane's texts or all of them.
//! A text that changes the vault's own book moves every lane, because a text prints the book's labels.
//! The vault executes the checked instructions. The registry checks the postconditions.

#![cfg_attr(not(feature = "idl-build"), no_std)]

extern crate alloc;

use anchor_lang::prelude::*;

mod compact;
mod error;
mod execution;
mod fee;
mod instructions;
mod own_book;
mod owner_signature;
mod policy;
mod scope_check;
mod state;

pub use error::BunkerError;
pub use fee::RelayFeeArgs;
pub use instructions::*;
pub use owner_signature::OwnerSignatureArgs;
/// The refusals of the intent that the vault runs, from 7000.
pub use sdp_intents_inner_intent::InnerError;
pub use state::{Bunker, BunkerV2, WalletLookupV1, BUNKER_SEED, OWNER_ED25519, VAULT_SEED, WALLET_LOOKUP_SEED};

declare_id!("BunkZidGvKuTyPBG1CuTURiA22ExLEb8y54HnK9zpnB3");

#[cfg(feature = "devnet")]
pub const CLUSTER: &str = "devnet";
#[cfg(all(feature = "testnet", not(feature = "devnet")))]
pub const CLUSTER: &str = "testnet";
#[cfg(not(any(feature = "devnet", feature = "testnet")))]
pub const CLUSTER: &str = "mainnet";

#[program]
pub mod bunker {
    use super::*;

    pub fn configure(ctx: &mut Context<Configure>, args: ConfigureArgs<'_>) -> Result<()> {
        Configure::handler(ctx, &args)
    }

    pub fn scope(ctx: &mut Context<Scope>, args: ScopeArgs<'_>) -> Result<()> {
        Scope::handler(ctx, &args)
    }

    pub fn cancel(ctx: &mut Context<Cancel>, args: CancelArgs<'_>) -> Result<()> {
        Cancel::handler(ctx, &args)
    }

    pub fn open(ctx: &mut Context<Open>, owner: Address) -> Result<()> {
        Open::handler(ctx, owner)
    }

    pub fn register_wallet(ctx: &mut Context<RegisterWallet>) -> Result<()> {
        RegisterWallet::handler(ctx)
    }

    pub fn execute_compact(ctx: &mut Context<ExecuteCompact>, args: CompactExecuteArgs<'_>) -> Result<()> {
        ExecuteCompact::handler(ctx, &args)
    }

    pub fn execute_compact_with_fee(ctx: &mut Context<ExecuteCompactWithFee>, args: CompactPaidArgs<'_>) -> Result<()> {
        ExecuteCompactWithFee::handler(ctx, &args)
    }
}
