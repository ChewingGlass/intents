//! The new owner's `accept_owner` of a proposal (`sdp_intents_bunker_text::OwnerProposal`). It is a
//! plain bunker call, not an intent. An Ed25519 owner signs the transaction. An ML-DSA-44 owner signs
//! [`accept_owner_text`], and its signature goes in the args or in the payer's signature buffer.

use sdp_intents_planner::{Budget, Instruction, Transaction};
use sdp_intents_registry_client::instruction_discriminator;
use sdp_intents_spec::{AccountRole, Address};

use super::compact::{SIGNATURE_IN_ARGS, SIGNATURE_IN_BUFFER};
use super::{
    key_account_address, meta, signature_buffer_address, vec_bytes, verify_units, OwnerKind, OwnerSignature,
    BUNKER_PROGRAM, HEAP_SIZE,
};

/// Where `accept_owner` names the bunker, the old owner's key account and the new owner's.
pub const ACCEPT_OWNER_BUNKER: usize = 0;
pub const ACCEPT_OWNER_PREVIOUS_KEY: usize = 2;
pub const ACCEPT_OWNER_KEY: usize = 3;

/// An owner of a bunker and its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BunkerOwner {
    pub owner: Address,
    pub kind: OwnerKind,
}

/// A proposed change of the owner of `bunker` from `previous` to `next`, until `expires_at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerChange {
    pub bunker: Address,
    pub previous: BunkerOwner,
    pub next: BunkerOwner,
    pub expires_at: u64,
}

/// The new owner's proof that the accept carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcceptProof<'a> {
    /// The Ed25519 new owner signs the transaction.
    TransactionSigner,
    /// The ML-DSA-44 new owner's signature of the accept text, in the args.
    Signature(OwnerSignature<'a>),
    /// The same signature, in the payer's signature buffer.
    SignatureBuffer,
}

/// `accept_owner` of `change`, which `payer` pays.
pub fn accept_owner_instruction(
    payer: &Address,
    change: &OwnerChange,
    proof: &AcceptProof<'_>,
) -> Result<Instruction, String> {
    let placeholder = meta(BUNKER_PROGRAM, AccountRole::Readonly);
    let (new_owner, buffer, signature) = match proof {
        AcceptProof::TransactionSigner => (meta(change.next.owner, AccountRole::ReadonlySigner), placeholder, vec![0]),
        AcceptProof::Signature(signature) => {
            let bytes = [&[1, SIGNATURE_IN_ARGS, signature.kind()][..], &vec_bytes(signature.bytes())?].concat();
            (placeholder, placeholder, bytes)
        }
        AcceptProof::SignatureBuffer => {
            let buffer = signature_buffer_address(&change.bunker, payer)?;
            (placeholder, meta(buffer, AccountRole::Writable), vec![1, SIGNATURE_IN_BUFFER])
        }
    };
    let accounts = vec![
        meta(change.bunker, AccountRole::Writable),
        meta(*payer, AccountRole::WritableSigner),
        meta(key_account_address(change.previous.kind, &change.previous.owner)?, AccountRole::Writable),
        meta(key_account_address(change.next.kind, &change.next.owner)?, AccountRole::Writable),
        meta(Address([0; 32]), AccountRole::Readonly),
        new_owner,
        buffer,
    ];
    let data = [
        &instruction_discriminator("accept_owner")[..],
        &change.next.owner.0,
        &[change.next.kind.get()],
        &change.expires_at.to_le_bytes(),
        &signature,
    ]
    .concat();

    Ok(Instruction { program: BUNKER_PROGRAM, accounts, data })
}

/// [`accept_owner_instruction`] as a transaction that `payer` pays. An ML-DSA-44 verification
/// needs more compute.
pub fn accept_owner_transaction(
    payer: &Address,
    change: &OwnerChange,
    proof: &AcceptProof<'_>,
) -> Result<Transaction, String> {
    Ok(Transaction {
        fee_payer: *payer,
        instructions: vec![accept_owner_instruction(payer, change, proof)?],
        budget: Budget {
            compute_unit_limit: verify_units(change.next.kind).saturating_add(100_000),
            loaded_accounts_data_size_limit: 1_000_000,
            heap_size: HEAP_SIZE,
        },
        priority_fee_lamports: 0,
    })
}

/// The text that an ML-DSA-44 new owner signs, which names the commitment that the bunker stores.
pub fn accept_owner_text(cluster: &str, bunker: &Address, commitment: &[u8; 32]) -> String {
    sdp_intents_bunker_text::bunker_accept_owner_text(cluster, bunker, commitment)
}
