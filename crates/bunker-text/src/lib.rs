//! The text that an owner signs, beyond the intent's part that the registry renders: the Vector
//! suffix, the private bunker's suffixes, and the scope rules. The Vector wallet, the ring program,
//! and each client build the same text from these functions.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

#[cfg(not(target_os = "solana"))]
mod execution;
pub mod offchain;
mod policy;
mod scope;
pub mod vector;

#[cfg(not(target_os = "solana"))]
pub use execution::has_execution_commitment;
#[cfg(not(target_os = "solana"))]
pub use policy::CLOCK_SKEW_SECONDS;
pub use policy::{MessageAge, MessageWindow, LONGEST_MAXIMUM_SECONDS, SHORTEST_MAXIMUM_SECONDS};
pub use scope::{
    candidate_keys, implementation_key, interface_key, organization_key, wrapper_key, ExactVersion, ScopeError,
    ScopeKind, ScopeRule,
};

use alloc::format;
use alloc::string::{String, ToString};
use core::num::NonZeroU64;

use sdp_intents_render::{base58, network_name, utc_time, with_decimals};
use sdp_intents_spec::Address;

/// `7Bnvxty4UvuJbUzn7FsBkJu2KEUiqwTQNwndhZcRbS3t`, the ring program with a bunker's private
/// instructions (`programs/private-earn`).
#[cfg(not(target_os = "solana"))]
pub const PRIVATE_EARN_PROGRAM: Address = Address([
    91, 233, 221, 3, 15, 4, 180, 30, 60, 209, 35, 7, 56, 203, 215, 245, 35, 181, 198, 228, 254, 85, 78, 177, 19, 10,
    90, 144, 138, 134, 162, 219,
]);
/// SHA-256 of `TSPP/derive/v1`, the application domain of the Privacy Rings derivation message.
#[cfg(not(target_os = "solana"))]
const DERIVATION_DOMAIN: [u8; 32] = [
    0x1d, 0x32, 0xa8, 0x85, 0x33, 0xaf, 0x12, 0xd3, 0x5e, 0x5a, 0xc6, 0xfc, 0xe8, 0x17, 0xa4, 0xcb, 0x81, 0x0b, 0xcc,
    0x41, 0x15, 0x38, 0x6b, 0x14, 0xa7, 0x8e, 0x8b, 0x2e, 0xf0, 0x9d, 0x86, 0x4c,
];
#[cfg(not(target_os = "solana"))]
const DERIVATION_PAYLOAD: &[u8] = b"TSPP/derive/v1";

/// The offchain message v0 that a private bunker's owner signs once to derive its keys
/// (`LocalKeys.fromDerivationSeed`): the signing domain, version 0, the application domain, format
/// 0, one signer, the signer's key, the length, and the payload.
#[cfg(not(target_os = "solana"))]
pub fn derivation_message(owner: &Address) -> alloc::vec::Vec<u8> {
    let length = [DERIVATION_PAYLOAD.len().to_le_bytes()[0], 0];

    [&[0xff][..], b"solana offchain", &[0], &DERIVATION_DOMAIN, &[0, 1], &owner.0, &length, DERIVATION_PAYLOAD].concat()
}

/// Private ring messages use a recent slot hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecentSlot {
    pub slot: u64,
    pub hash: [u8; 32],
}

impl RecentSlot {
    /// The newest slot that the SlotHashes sysvar's data holds: the entries come newest first,
    /// after a `u64` count. A text that names it stays valid for the longest time.
    pub fn newest(slot_hashes_data: &[u8]) -> Option<Self> {
        let (slot, hash) = slot_hashes_data.get(8..48)?.split_first_chunk::<8>()?;

        Some(Self { slot: u64::from_le_bytes(*slot), hash: *hash.first_chunk::<32>()? })
    }
}

/// The base58 characters of a recent slot's hash that a bunker's text names.
pub const RECENT_HASH_CHARS: usize = 12;

/// An optional, exact payment from the wallet to a relay. The system-program address names SOL;
/// every other asset is a token mint, and `amount` is always in base units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayFee {
    pub mint: Address,
    pub amount: NonZeroU64,
    pub recipient: Address,
}

impl RelayFee {
    /// The payment is outside the registry's intent, but inside the owner's signature. Token
    /// amounts deliberately use base units and the full mint, so a relay cannot supply a false
    /// symbol or scale.
    pub fn line(&self) -> String {
        let amount = if self.mint == Address([0; 32]) {
            format!("{} SOL", with_decimals(self.amount.to_string(), Some(9)))
        } else {
            format!("{} base units of token {}", self.amount, base58(&self.mint))
        };

        format!("Relay: {amount} to {}", base58(&self.recipient))
    }
}

/// Private messages name their expiry and recent slot on separate lines.
fn expiry_text(expires_at: u64, recent: &RecentSlot) -> String {
    format!("\nExpires: {}\nAfter slot: {}", utc_time(expires_at), recent_text(recent))
}

/// `<slot> <the first characters of its hash>`.
fn recent_text(recent: &RecentSlot) -> String {
    let hash = base58(&Address(recent.hash));

    format!("{} {}", recent.slot, hash.get(..RECENT_HASH_CHARS).unwrap_or(&hash))
}

/// Private messages use nullifiers instead of a nonce.
pub fn bunker_private_suffix(cluster: &str, expires_at: u64, recent: &RecentSlot) -> String {
    format!("\nNetwork: {}\n\nBunker: private{}", network_name(cluster), expiry_text(expires_at, recent))
}

/// A transfer's private values: the amount in base units, and the mint.
pub struct TransferValues<'a> {
    pub amount: u64,
    pub mint: &'a Address,
}

/// The text of a bunker owner's private transfer: `send <amount> base units of <mint> to
/// <recipient> privately`, then the private suffix. The amount takes 20 characters and the mint 44,
/// each right-aligned with spaces, so that the text's first 88 bytes have one layout. The ring
/// program cannot see the values, and renders each one as `*`. The circuit proves that the owner
/// signed the values that the recipient's note holds.
pub fn bunker_transfer_text(
    values: Option<TransferValues<'_>>,
    recipient: &Address,
    cluster: &str,
    expires_at: u64,
    recent: &RecentSlot,
    private_tx_hash: &[u8; 32],
) -> String {
    let (amount, mint) = match values {
        Some(values) => (format!("{:>20}", values.amount), format!("{:>44}", base58(values.mint))),
        None => ("*".repeat(20), "*".repeat(44)),
    };

    let commitment = solana_sha256_hasher::hashv(&[b"sdp-intents/private-transfer/v1", private_tx_hash]).to_bytes();

    format!(
        "send {amount} base units of {mint} to {} privately{}\nSpend commitment v1: {}",
        base58(recipient),
        bunker_private_suffix(cluster, expires_at, recent),
        base58(&Address(commitment))
    )
}

/// What a private call of a bunker owner through the ring program's float adds after the intent's
/// text. The float keeps what the wallet's rounding leaves, at most one grid step of each token.
pub const FLOAT_RETAINED_DECIMAL_PLACES: u8 = 2;

/// What a private call through the ring program's float adds after the intent's text: the float's
/// note, then the private suffix.
pub fn bunker_execute_suffix(cluster: &str, expires_at: u64, recent: &RecentSlot) -> String {
    let cap = with_decimals("1".to_string(), Some(FLOAT_RETAINED_DECIMAL_PLACES));

    format!(
        "\n\nRounding: leaves at most {cap} of each token to the float{}",
        bunker_private_suffix(cluster, expires_at, recent)
    )
}

/// A public deposit into a bunker owner's new note: the amount in base units, the mint's decimals,
/// the mint, and the account that pays.
pub struct ShieldValues<'a> {
    pub amount: u64,
    pub decimals: u8,
    pub mint: &'a Address,
    pub depositor: &'a Address,
}

/// The text of a bunker owner's shield: `shield <amount> of <mint> from <depositor>`, then the
/// private suffix.
pub fn bunker_shield_text(shield: &ShieldValues<'_>, cluster: &str, expires_at: u64, recent: &RecentSlot) -> String {
    format!(
        "shield {} of {} from {}{}",
        with_decimals(shield.amount.to_string(), Some(shield.decimals)),
        base58(shield.mint),
        base58(shield.depositor),
        bunker_private_suffix(cluster, expires_at, recent)
    )
}

#[cfg(test)]
mod private_transfer_tests {
    use super::*;

    #[test]
    fn equal_transfer_terms_commit_to_each_spend_separately() {
        let recent = RecentSlot { slot: 1, hash: [1; 32] };
        let recipient = Address([2; 32]);
        let mint = Address([3; 32]);
        let signed = |hash| {
            let values = TransferValues { amount: 25, mint: &mint };

            bunker_transfer_text(Some(values), &recipient, "devnet", 1_800_000_000, &recent, hash)
        };
        let public = |hash| bunker_transfer_text(None, &recipient, "devnet", 1_800_000_000, &recent, hash);

        assert_ne!(signed(&[4; 32]), signed(&[5; 32]));
        assert_ne!(public(&[4; 32]), public(&[5; 32]));
        assert_eq!(signed(&[4; 32]).get(88..), public(&[4; 32]).get(88..));
    }
}
