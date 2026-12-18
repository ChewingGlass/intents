//! The text that a Vector account owner signs after the registry's part: the network and nonce
//! suffix, and the cancel text. The verifiers and each client build the same text from these
//! functions.

use alloc::format;
use alloc::string::String;
#[cfg(not(target_os = "solana"))]
use core::num::NonZeroU64;

use intents_render::base58;
use intents_spec::chain::cluster::Cluster;
use intents_spec::Address;

/// An optional, exact payment from the wallet to a relay. The system-program address names SOL;
/// every other asset is a token mint, and `amount` is always in base units.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayFee {
    pub mint: Address,
    pub amount: NonZeroU64,
    pub recipient: Address,
}

pub fn vector_message_suffix(cluster: Cluster, effective_nonce: &[u8; 32]) -> String {
    ["\nNetwork: ", cluster.network(), "\nNonce: ", &base58(&Address(*effective_nonce))].concat()
}

/// The text that moves one nonce and runs nothing as the wallet. A cancel has no `Valid:` line, so no
/// intent text equals it. A relayed cancel puts the registry's `Relay:` line before `Network:`.
pub fn vector_cancel_message(
    cluster: Cluster,
    lane: Option<&Address>,
    effective_nonce: &[u8; 32],
    relay_line: Option<&str>,
) -> String {
    let relay = relay_line.map_or_else(String::new, |line| format!("\n{line}"));
    let suffix = vector_message_suffix(cluster, effective_nonce);

    match lane {
        Some(lane) => format!("cancel every unsent text in lane {}{relay}{suffix}", base58(lane)),
        None => format!("cancel every unsent text{relay}{suffix}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `apps/wallet/src/devnet/cancel.test.ts` pins the same texts.
    #[test]
    fn the_cancel_text_names_the_lane_and_has_no_window() {
        let lane = Address([1; 32]);
        let suffix = "\nNetwork: Devnet\nNonce: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR";

        assert_eq!(
            vector_cancel_message(Cluster::Devnet, None, &[2; 32], None),
            format!("cancel every unsent text{suffix}")
        );
        assert_eq!(
            vector_cancel_message(Cluster::Devnet, Some(&lane), &[2; 32], None),
            format!("cancel every unsent text in lane 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi{suffix}")
        );
    }

    #[test]
    fn a_relayed_cancel_text_has_the_relay_line_before_the_network() {
        let relay = intents_render::relay_line(5_000, &Address([1; 32]));

        assert_eq!(
            vector_cancel_message(Cluster::Devnet, None, &[2; 32], Some(&relay)),
            "cancel every unsent text\nRelay: 0.000005 SOL to 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi\nNetwork: Devnet\nNonce: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR"
        );
    }
}
