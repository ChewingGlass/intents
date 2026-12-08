use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use sdp_intents_render::base58;
use sdp_intents_spec::{Address, SpecError};

use crate::deposit_prices::DepositPrice;

/// Token accounts and program used by a relay payment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayTokenAccounts {
    pub source: Address,
    pub destination: Address,
    pub token_program: Address,
}

const COMMITMENT_LINE: &str = "Commitment v1: ";
const DOMAIN: &[u8] = b"SDP Bunker execution authorization v1";

/// Commits to the registry check and the ordered account keys that it uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutionCommitment {
    digest: [u8; 32],
    deposit_prices: Vec<DepositPrice>,
}

impl ExecutionCommitment {
    /// The expanded check includes the document IDs, typed inputs, and indexed instructions.
    /// Its layout includes the options, recorded builder values, and nested witnesses.
    pub fn new(check: &[u8], accounts: &[Address], relay: Option<&RelayTokenAccounts>) -> Result<Self, SpecError> {
        let length = u32::try_from(check.len()).map_err(|_| SpecError::TooLarge)?.to_le_bytes();
        let count = u32::try_from(accounts.len()).map_err(|_| SpecError::TooLarge)?.to_le_bytes();
        let relay_keys = relay.map(|relay| [relay.source, relay.destination, relay.token_program]);
        let relay_keys = relay_keys.as_ref().map_or(&[][..], |keys| keys.as_slice());
        let hash = solana_sha256_hasher::hashv(&[
            DOMAIN,
            &length,
            check,
            &count,
            bytemuck::cast_slice(accounts),
            bytemuck::cast_slice(relay_keys),
        ]);

        let deposit_prices = DepositPrice::read(check, accounts)?;

        Ok(Self { digest: hash.to_bytes(), deposit_prices })
    }

    pub fn price_lines(&self) -> impl Iterator<Item = String> + '_ {
        self.deposit_prices.iter().map(DepositPrice::line)
    }

    pub(crate) fn line(&self) -> String {
        format!("{COMMITMENT_LINE}{}", base58(&Address(self.digest)))
    }
}

/// Only history uses this marker to reconstruct text from before execution commitments.
pub fn has_execution_commitment(suffix: &[u8]) -> bool {
    suffix.split(|byte| *byte == b'\n').any(|line| line.starts_with(COMMITMENT_LINE.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_one_economic_term_changes_the_commitment() {
        let check = |min_a: u64, min_b: u64, quote: u128| {
            [&min_a.to_le_bytes()[..], &min_b.to_le_bytes(), &quote.to_le_bytes()].concat()
        };
        let keys = [Address([1; 32])];
        let commitment = |check: &[u8]| ExecutionCommitment::new(check, &keys, None).unwrap();
        let original = commitment(&check(9, 8, 77));

        assert_ne!(original, commitment(&check(8, 8, 77)));
        assert_ne!(original, commitment(&check(9, 7, 77)));
        assert_ne!(original, commitment(&check(9, 8, 76)));
    }

    #[test]
    fn commits_to_the_relay_token_accounts() {
        let original = RelayTokenAccounts {
            source: Address([1; 32]),
            destination: Address([2; 32]),
            token_program: Address([3; 32]),
        };
        let changed = RelayTokenAccounts { source: Address([4; 32]), ..original };
        let commitment = |relay: Option<&RelayTokenAccounts>| ExecutionCommitment::new(b"check", &[], relay).unwrap();

        assert_ne!(commitment(Some(&original)), commitment(Some(&changed)));
        assert_ne!(commitment(Some(&original)), commitment(None));
    }

    #[test]
    fn commits_to_check_bytes_and_ordered_account_keys() {
        let accounts = [Address([1; 32]), Address([2; 32])];
        let before = ExecutionCommitment::new(b"check", &accounts, None).unwrap();
        let pinned = [
            0xc7, 0x05, 0x93, 0xa1, 0x18, 0x85, 0x52, 0xe1, 0xb7, 0xcc, 0xc2, 0xed, 0xa8, 0x8e, 0xaa, 0xda, 0x4e, 0x92,
            0x6f, 0x71, 0xf3, 0x0b, 0x01, 0x5c, 0x7d, 0x1e, 0xdf, 0x75, 0x43, 0xe1, 0x49, 0xe9,
        ];

        assert_eq!(before.digest, pinned);
        assert_ne!(before, ExecutionCommitment::new(b"checK", &accounts, None).unwrap());
        assert_ne!(before, ExecutionCommitment::new(b"check", &[accounts[1], accounts[0]], None).unwrap());
        assert_ne!(before, ExecutionCommitment::new(b"check", &[accounts[0]], None).unwrap());
        assert_ne!(before, ExecutionCommitment::new(b"check", &[accounts[0], Address([3; 32])], None).unwrap());
        assert_ne!(before, ExecutionCommitment::new(b"check\x01", &accounts, None).unwrap());
    }
}
