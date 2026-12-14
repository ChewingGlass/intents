use alloc::{format, string::String};
use core::num::NonZeroU64;

use crate::RelayFee;
use sdp_intents_render::base58;
use sdp_intents_spec::cluster::Cluster;
use sdp_intents_spec::Address;

pub fn vector_message_suffix(cluster: Cluster, effective_nonce: &[u8; 32]) -> String {
    format!("\nNetwork: {}\nNonce: {}", cluster.network(), base58(&Address(*effective_nonce)))
}

/// The text that moves one nonce and runs nothing. A cancel has no `Valid:` line, so no intent text equals it.
pub fn vector_cancel_message(cluster: Cluster, lane: Option<&Address>, effective_nonce: &[u8; 32]) -> String {
    let suffix = vector_message_suffix(cluster, effective_nonce);

    match lane {
        Some(lane) => format!("cancel every unsent text in lane {}{suffix}", base58(lane)),
        None => format!("cancel every unsent text{suffix}"),
    }
}

pub fn vector_relay_message(
    message: &str,
    cluster: Cluster,
    effective_nonce: &[u8; 32],
    amount: NonZeroU64,
    payer: Address,
) -> Option<String> {
    let (intent, valid) = message.rsplit_once("\n\nValid: ")?;
    let suffix = vector_message_suffix(cluster, effective_nonce);
    let fee = RelayFee { mint: Address::default(), amount, recipient: payer };

    Some(format!("{intent}\n\n{}{suffix}\nValid: {valid}", fee.line()))
}
