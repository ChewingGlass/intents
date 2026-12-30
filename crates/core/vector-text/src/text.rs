//! The text that a Vector account owner signs after the registry's part: the network and nonce
//! suffix, and the cancel text. The verifiers and each client build the same text from these
//! functions.

use alloc::string::String;

use intents_render::base58;
use intents_spec::chain::cluster::Cluster;
use intents_spec::Address;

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
    let lane = lane.map(base58);
    let [in_lane, lane] = lane.as_deref().map_or(["", ""], |lane| [" in lane ", lane]);
    let [line_break, relay_line] = relay_line.map_or(["", ""], |line| ["\n", line]);
    let suffix = vector_message_suffix(cluster, effective_nonce);

    ["cancel every unsent text", in_lane, lane, line_break, relay_line, &suffix].concat()
}

#[cfg(test)]
mod tests {
    use alloc::format;

    use super::*;

    /// A Ledger signs at most 1,212 bytes of an off-chain message. The registry returns at most
    /// `MAX_CHECKED_TEXT_LEN` bytes, and the longest network and nonce lines fit after them.
    #[test]
    fn the_longest_checked_text_with_its_suffix_fits_a_ledger() {
        let suffix = vector_message_suffix(Cluster::Localnet, &[u8::MAX; 32]);

        assert_eq!(suffix.len(), 70);
        assert!(intents_spec::registry::checks::MAX_CHECKED_TEXT_LEN + suffix.len() <= 1_212);
    }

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
        assert_eq!(
            vector_cancel_message(Cluster::Devnet, Some(&Address([1; 32])), &[2; 32], Some(&relay)),
            "cancel every unsent text in lane 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi\nRelay: 0.000005 SOL to 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi\nNetwork: Devnet\nNonce: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR"
        );
    }
}
