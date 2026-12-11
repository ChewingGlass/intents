//! The owner signs readable intent text. The vault PDA holds the funds.
//! `execute` asks the registry to check the intent and render its part of the text into the intent
//! scratch account. The bunker then verifies the owner's signature over that part and the suffix.
//! The signed suffix binds a lane's nonce, validity window, rent cap, and optional relay payment.
//! Texts on different lanes land in any order. A signed cancel stops one lane's texts or all of them.
//! A text that changes the vault's own book moves every lane, because a text prints the book's labels.
//! The vault executes the checked instructions. The registry checks the postconditions.
//! The owner changes the bunker itself through admin intents that a vault signs, unless the bunker
//! has a config authority, which then alone changes it (`admin.rs`). A new owner accepts a proposed
//! change of owner with its own proof (`rotation.rs`).

#![cfg_attr(not(feature = "idl-build"), no_std)]

extern crate alloc;

use anchor_lang::prelude::*;

mod admin;
mod compact;
mod error;
mod execution;
mod fee;
mod instructions;
mod new_bunker;
mod own_book;
mod own_call;
mod owner_signature;
mod policy;
#[cfg(kani)]
mod proofs;
mod rotation;
mod scope_check;
mod scope_entries;
mod signature_source;
mod state;

pub use error::BunkerError;
pub use instructions::*;
pub use owner_signature::OwnerSignatureArgs;
/// The refusals of the intent that the vault runs, from 7000.
pub use sdp_intents_inner_intent::InnerError;
pub use signature_source::OwnerSignatureSource;
pub use state::{
    Bunker, BunkerPauseV1, BunkerPauseV2, BunkerV1, StoredMessageAge, WalletLookupV1, BUNKER_SEED, DEFAULT_VAULT_INDEX,
    MAX_PAUSE_SECONDS, OWNER_ED25519, OWNER_KEY_SEED, OWNER_ML_DSA_44, PAUSE_SEED, VAULT_SEED, WALLET_LOOKUP_SEED,
};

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

    pub fn propose_owner(ctx: &mut Context<ProposeOwner>, args: ProposeOwnerArgs) -> Result<()> {
        ProposeOwner::handler(ctx, &args)
    }

    pub fn cancel_owner_proposal(ctx: &mut Context<CancelOwnerProposal>, args: CancelOwnerProposalArgs) -> Result<()> {
        CancelOwnerProposal::handler(ctx, &args)
    }

    pub fn accept_owner(ctx: &mut Context<AcceptOwner>, args: AcceptOwnerArgs<'_>) -> Result<()> {
        AcceptOwner::handler(ctx, &args)
    }

    pub fn configure(ctx: &mut Context<Configure>, args: ConfigureArgs) -> Result<()> {
        Configure::handler(ctx, &args)
    }

    pub fn widen_scope(ctx: &mut Context<ChangeScope>, args: WidenScopeArgs) -> Result<()> {
        ChangeScope::widen(ctx, &args)
    }

    pub fn narrow_scope(ctx: &mut Context<ChangeScope>, args: NarrowScopeArgs) -> Result<()> {
        ChangeScope::narrow(ctx, &args)
    }

    pub fn add_vault(ctx: &mut Context<AddVault>, args: AddVaultArgs) -> Result<()> {
        AddVault::handler(ctx, &args)
    }

    pub fn set_config_authority(ctx: &mut Context<SetConfigAuthority>, args: SetConfigAuthorityArgs) -> Result<()> {
        SetConfigAuthority::handler(ctx, &args)
    }

    pub fn initialize_pause(ctx: &mut Context<InitializePause>, pause_authority: Address) -> Result<()> {
        InitializePause::handler(ctx, pause_authority)
    }

    pub fn set_paused(ctx: &mut Context<ChangePause>, paused: bool) -> Result<()> {
        ChangePause::set_paused(ctx, paused)
    }

    pub fn set_pause_authority(ctx: &mut Context<SetPauseAuthority>, pause_authority: Address) -> Result<()> {
        SetPauseAuthority::handler(ctx, pause_authority)
    }

    pub fn cancel(ctx: &mut Context<Cancel>, args: CancelArgs<'_>) -> Result<()> {
        Cancel::handler(ctx, &args)
    }

    pub fn open(ctx: &mut Context<Open>, args: OpenArgs<'_>) -> Result<()> {
        Open::handler(ctx, &args)
    }

    pub fn register_key(ctx: &mut Context<RegisterKey>, args: RegisterKeyArgs<'_>) -> Result<()> {
        RegisterKey::handler(ctx, &args)
    }

    pub fn execute(ctx: &mut Context<Execute>, args: ExecuteArgs<'_>) -> Result<()> {
        Execute::handler(ctx, &args)
    }

    pub fn write_signature_buffer(
        ctx: &mut Context<WriteSignatureBuffer>,
        signature: OwnerSignatureArgs<'_>,
    ) -> Result<()> {
        WriteSignatureBuffer::handler(ctx, &signature)
    }

    pub fn close_signature_buffer(ctx: &mut Context<CloseSignatureBuffer>) -> Result<()> {
        CloseSignatureBuffer::handler(ctx)
    }
}
