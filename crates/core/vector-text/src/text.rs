//! The text that a Vector account owner signs beyond the intent's part: the network and nonce
//! suffix, the cancel text, the rent line and the relay lines. The verifiers, the registry and each
//! client build the same text from these functions.

use alloc::format;
use alloc::string::{String, ToString};
use core::num::NonZeroU64;

use intents_render::{base58, printed_text, rent_line, with_decimals};
use intents_spec::chain::cluster::Cluster;
use intents_spec::Address;
use solana_program_error::ProgramError;

use crate::operation::Relay;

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
        let digits = self.amount.get().to_string();
        let amount = if self.mint == Address([0; 32]) {
            [with_decimals(digits, Some(9)).as_str(), " SOL"].concat()
        } else {
            [digits.as_str(), " base units of token ", &base58(&self.mint)].concat()
        };

        ["Relay: ", &amount, " to ", &base58(&self.recipient)].concat()
    }
}

pub fn vector_message_suffix(cluster: Cluster, effective_nonce: &[u8; 32]) -> String {
    ["\nNetwork: ", cluster.network(), "\nNonce: ", &base58(&Address(*effective_nonce))].concat()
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
        _ => [rent_line(rent_cap, &label.map_or_else(|| base58(payer), printed_text)).as_str(), "\n"].concat(),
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

    Some([head, "\n", &fee.line(), &suffix, "\nValid: ", valid].concat())
}

/// The whole text of an intent: the rendered part, the `Relay:` lines of a paid text, and the suffix.
pub enum SignedText<'a> {
    Unpaid { part: &'a [u8], suffix: String },
    Relayed(String),
}

impl<'a> SignedText<'a> {
    pub fn new(
        part: &'a [u8],
        relay: Option<&Relay>,
        cluster: Cluster,
        effective_nonce: &[u8; 32],
    ) -> Result<Self, ProgramError> {
        let Some(relay) = relay else {
            return Ok(Self::Unpaid { part, suffix: vector_message_suffix(cluster, effective_nonce) });
        };

        let intent = core::str::from_utf8(part).map_err(|_| ProgramError::InvalidInstructionData)?;
        let text = vector_relay_message(intent, cluster, effective_nonce, relay.amount, relay.recipient)
            .ok_or(ProgramError::InvalidInstructionData)?;

        Ok(Self::Relayed(text))
    }

    /// The text in the pieces that a scheme hashes in order. A relayed text is one piece.
    pub fn parts(&self) -> [&[u8]; 2] {
        match self {
            Self::Unpaid { part, suffix } => [part, suffix.as_bytes()],
            Self::Relayed(text) => [text.as_bytes(), &[]],
        }
    }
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
