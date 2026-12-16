//! The text that a Vector account owner signs: the network and nonce suffix, the cancel text, the
//! rent line and the relay lines. A program, the verifier and each client build the same text from
//! these functions.

#![no_std]

extern crate alloc;

use alloc::{format, string::String};
use core::num::NonZeroU64;

use intents_bunker_text::RelayFee;
use intents_render::{base58, printed_text, rent_line};
use intents_spec::cluster::Cluster;
use intents_spec::Address;

pub fn vector_message_suffix(cluster: Cluster, effective_nonce: &[u8; 32]) -> String {
    format!("\nNetwork: {}\nNonce: {}", cluster.network(), base58(&Address(*effective_nonce)))
}

/// The text that moves one nonce and runs nothing as the wallet. A cancel has no `Valid:` line, so no
/// intent text equals it. A relayed cancel puts its `Relay:` line before `Network:`, as an intent does.
pub fn vector_cancel_message(
    cluster: Cluster,
    lane: Option<&Address>,
    effective_nonce: &[u8; 32],
    relay: Option<&RelayFee>,
) -> String {
    let relay = relay.map_or_else(String::new, |fee| format!("\n{}", fee.line()));
    let suffix = vector_message_suffix(cluster, effective_nonce);

    match lane {
        Some(lane) => format!("cancel every unsent text in lane {}{relay}{suffix}", base58(lane)),
        None => format!("cancel every unsent text{relay}{suffix}"),
    }
}

/// The `Rent:` line of a Vector text with its line break, or nothing when `rent_cap` is zero. `label`
/// is the payer's label from its own book. Without one, the line names the payer's address.
pub fn vector_rent_block(rent_cap: u64, payer: &Address, label: Option<&str>) -> String {
    match rent_cap {
        0 => String::new(),
        _ => format!("{}\n", rent_line(rent_cap, &label.map_or_else(|| base58(payer), printed_text))),
    }
}

/// Moves the `Valid:` line of `message` after the relay lines. The message ends with a blank line
/// or with a `Rent:` line before `Valid:`, so the relay lines follow either one.
pub fn vector_relay_message(
    message: &str,
    cluster: Cluster,
    effective_nonce: &[u8; 32],
    amount: NonZeroU64,
    payer: Address,
) -> Option<String> {
    let (head, valid) = message.rsplit_once("\nValid: ")?;
    let suffix = vector_message_suffix(cluster, effective_nonce);
    let fee = RelayFee { mint: Address::default(), amount, recipient: payer };

    Some(format!("{head}\n{}{suffix}\nValid: {valid}", fee.line()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relayed(message: &str) -> Option<String> {
        let amount = NonZeroU64::new(1_000)?;

        vector_relay_message(message, Cluster::Localnet, &[7; 32], amount, Address([3; 32]))
    }

    #[test]
    fn a_relay_puts_its_lines_after_the_rent_line_or_the_blank_line() {
        let amount = NonZeroU64::new(1_000).unwrap();
        let fee = RelayFee { mint: Address::default(), amount, recipient: Address([3; 32]) }.line();
        let suffix = vector_message_suffix(Cluster::Localnet, &[7; 32]);
        let plain = relayed("part\n\nValid: until 00:01:00 UTC").unwrap();
        let rented = relayed("part\n\nRent: up to 0.1 SOL from Bob\nValid: until 00:01:00 UTC").unwrap();

        assert_eq!(plain, format!("part\n\n{fee}{suffix}\nValid: until 00:01:00 UTC"));
        assert_eq!(rented, format!("part\n\nRent: up to 0.1 SOL from Bob\n{fee}{suffix}\nValid: until 00:01:00 UTC"));
    }

    #[test]
    fn a_relayed_cancel_puts_its_relay_line_before_the_network() {
        let amount = NonZeroU64::new(1_000).unwrap();
        let fee = RelayFee { mint: Address::default(), amount, recipient: Address([3; 32]) };
        let suffix = vector_message_suffix(Cluster::Localnet, &[7; 32]);
        let cancel = vector_cancel_message(Cluster::Localnet, None, &[7; 32], Some(&fee));

        assert_eq!(cancel, format!("cancel every unsent text\n{}{suffix}", fee.line()));
    }

    #[test]
    fn the_rent_line_names_a_label_or_the_address() {
        let payer = Address([5; 32]);

        assert_eq!(vector_rent_block(0, &payer, Some("vault")), "");
        assert_eq!(vector_rent_block(2_039_280, &payer, Some("vault")), "Rent: up to 0.00203928 SOL from vault\n");
        assert_eq!(
            vector_rent_block(2_039_280, &payer, Some("my vault")),
            "Rent: up to 0.00203928 SOL from \"my vault\"\n"
        );
        assert_eq!(
            vector_rent_block(2_039_280, &payer, None),
            format!("Rent: up to 0.00203928 SOL from {}\n", base58(&payer))
        );
    }
}
