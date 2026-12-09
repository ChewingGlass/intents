use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::num::NonZeroU32;
use sdp_intents_render::{base58, network_name, utc_time};

use crate::{BunkerRent, RelayFee};
use sdp_intents_spec::{Address, SpecError};

use crate::nonce::{BadLane, BunkerNonces, EpochNonce, Lane, LaneNonce};

/// How far before the Clock that it reads a text's `Valid from` starts. A load-balanced RPC's nodes
/// can lag one another, and a node behind the one that the planner read still accepts the text.
pub const CLOCK_SKEW_SECONDS: u64 = 30;

pub const WALLET_LOOKUP_LEN: usize = 48;
pub const WALLET_LOOKUP_DISCRIMINATOR: [u8; 8] = [125, 129, 197, 58, 215, 43, 36, 153];

/// The longest time from a text's start to its end, from [`SHORTEST_MAXIMUM_SECONDS`] to
/// [`LONGEST_MAXIMUM_SECONDS`]. A bunker's account holds the owner's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageAge(NonZeroU32);

impl MessageAge {
    pub const DEFAULT: Self = Self(NonZeroU32::MIN.saturating_add(299));
    pub const LONGEST: Self = Self(NonZeroU32::MIN.saturating_add(LONGEST_MAXIMUM_SECONDS - 1));

    pub const fn seconds(self) -> u32 {
        self.0.get()
    }

    /// The seconds as a bunker's account stores them.
    pub const fn to_le_bytes(self) -> [u8; 4] {
        self.0.get().to_le_bytes()
    }
}

/// A maximum shorter than this leaves no time for a text that starts `CLOCK_SKEW_SECONDS` early
/// to land, and the owner could not sign the settings change that raises it.
pub const SHORTEST_MAXIMUM_SECONDS: u32 = 120;
pub const LONGEST_MAXIMUM_SECONDS: u32 = 30 * 24 * 60 * 60;

impl TryFrom<u32> for MessageAge {
    type Error = SpecError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        let bounded = (SHORTEST_MAXIMUM_SECONDS..=LONGEST_MAXIMUM_SECONDS).contains(&value);

        NonZeroU32::new(value).filter(|_| bounded).map(Self).ok_or(SpecError::OutOfBounds)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageWindow {
    issued_at: u64,
    expires_at: u64,
}

impl MessageWindow {
    pub fn new(issued_at: u64, expires_at: u64, now: u64, maximum: MessageAge) -> Result<Self, SpecError> {
        let age = expires_at.checked_sub(issued_at).ok_or(SpecError::OutOfBounds)?;
        if issued_at > now || now >= expires_at || age == 0 || age > u64::from(maximum.seconds()) {
            return Err(SpecError::OutOfBounds);
        }

        Ok(Self { issued_at, expires_at })
    }

    pub fn issued_at(self) -> u64 {
        self.issued_at
    }

    pub fn expires_at(self) -> u64 {
        self.expires_at
    }

    /// `Valid: <date> <time> to <time> UTC`, with the second date only when the window crosses a
    /// day.
    pub(crate) fn text(self) -> String {
        let (from, to) = (DateTime::of(self.issued_at), DateTime::of(self.expires_at));

        match from.date == to.date {
            true => format!("Valid: {} {} to {} UTC", from.date, from.time, to.time),
            false => format!("Valid: {} {} to {} {} UTC", from.date, from.time, to.date, to.time),
        }
    }
}

/// A UTC time as its date and its time of day, such as `2026-12-04` and `05:26:33`.
struct DateTime {
    date: String,
    time: String,
}

impl DateTime {
    fn of(unix_seconds: u64) -> Self {
        let text = utc_time(unix_seconds);
        let part = |range: core::ops::Range<usize>| text.get(range).unwrap_or_default().to_owned();

        Self { date: part(0..10), time: part(11..19) }
    }
}

/// What the bunker adds to the intents' text, after a blank line: the rent that the vault pays, a
/// relay's fee, the vault's index, the network, the nonce, and the window. The nonce derives from
/// the bunker's address, so it names the bunker, and the bunker and the index fix the vault. So a
/// text runs only from the vault that it was signed for.
pub fn bunker_message_suffix(
    cluster: &str,
    vault_index: u8,
    nonce: &LaneNonce,
    window: MessageWindow,
    rent: Option<&BunkerRent<'_>>,
    fee: Option<&RelayFee>,
) -> String {
    let lines = [
        rent.and_then(BunkerRent::line),
        fee.map(RelayFee::line),
        Some(format!("Vault: {vault_index}")),
        Some(format!("Network: {}", network_name(cluster))),
        Some(format!("Nonce: {}", nonce.text())),
        Some(window.text()),
    ];

    let lines = lines.into_iter().flatten().collect::<Vec<_>>();

    format!("\n\n{}", lines.join("\n"))
}

/// A settings change moves the epoch, so it cancels every text that has not run. No book labels the
/// vault here, so the text names it by its address.
pub fn bunker_settings_text(
    cluster: &str,
    vault: &Address,
    nonce: &EpochNonce,
    maximum: MessageAge,
    window: MessageWindow,
) -> String {
    format!(
        "set maximum message lifetime to {} seconds for vault {} and cancel every unexecuted text\n\nNetwork: {}\nNonce: {}\n{}",
        maximum.seconds(),
        base58(vault),
        network_name(cluster),
        nonce.text(),
        window.text()
    )
}

/// What a cancel stops: every text that has not run, or the texts of one lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelScope {
    All(EpochNonce),
    Lane(LaneNonce),
}

impl CancelScope {
    /// The cancel of every text when `lane` is `None`, or of the texts of `lane`.
    pub fn of(nonces: &BunkerNonces, lane: Option<u8>) -> Result<Self, BadLane> {
        Ok(match lane {
            None => Self::All(nonces.epoch_nonce()),
            Some(lane) => Self::Lane(nonces.lane_nonce(Lane::try_from(lane)?)),
        })
    }

    /// The nonce that the cancel names, as its text states it.
    pub fn nonce_text(&self) -> String {
        match self {
            Self::All(nonce) => nonce.text(),
            Self::Lane(nonce) => nonce.text(),
        }
    }
}

/// A cancel has no window. It stays valid until the nonce that it names moves. It names the vault by
/// its address.
pub fn bunker_cancel_text(cluster: &str, vault: &Address, scope: &CancelScope) -> String {
    let what = match scope {
        CancelScope::All(_) => String::new(),
        CancelScope::Lane(nonce) => format!(" in lane {}", nonce.lane.get()),
    };

    format!(
        "cancel every unexecuted text{what} of vault {}\n\nNetwork: {}\nNonce: {}",
        base58(vault),
        network_name(cluster),
        scope.nonce_text()
    )
}

/// The text that an owner signs to open its bunker. A bunker opens once, because `open` creates its
/// account, so the text names no nonce.
/// `programs/bunker/tests/no_close.rs` fails when a bunker can close, which needs a nonce here.
pub fn bunker_open_text(cluster: &str, bunker: &Address, vault: &Address) -> String {
    format!("open bunker {} with vault {}\n\nNetwork: {}", base58(bunker), base58(vault), network_name(cluster))
}

/// A vault's wallet lookup (`programs/bunker`, `WalletLookupV1`): the bunker whose vault derives it,
/// and the vault's index. Neither changes, so a reader of the owner reads it from the bunker.
pub struct WalletLookup<'a> {
    bunker: &'a [u8; 32],
    vault_index: u8,
}

impl<'a> WalletLookup<'a> {
    /// The discriminator, version 1, the bunker, the vault's index, the bump, then five reserved
    /// bytes that must be zero.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        if bytes.len() != WALLET_LOOKUP_LEN
            || bytes.get(..8) != Some(&WALLET_LOOKUP_DISCRIMINATOR)
            || bytes.get(8) != Some(&1)
            || bytes.get(43..) != Some(&[0; 5])
        {
            return Err(SpecError::UnsupportedVersion);
        }

        let bunker = bytes.get(9..41).and_then(|bytes| bytes.first_chunk::<32>()).ok_or(SpecError::Truncated)?;
        let vault_index = *bytes.get(41).ok_or(SpecError::Truncated)?;

        Ok(Self { bunker, vault_index })
    }

    pub fn bunker(&self) -> Address {
        Address(*self.bunker)
    }

    pub fn vault_index(&self) -> u8 {
        self.vault_index
    }
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<WalletLookup<'_>>() == 16);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<WalletLookup<'_>>() == 8);
const _: () = assert!(core::mem::align_of::<WalletLookup<'_>>() == core::mem::align_of::<usize>());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BunkerNonces;

    #[test]
    fn default_and_configured_windows_have_exact_bounds() {
        assert_eq!(MessageAge::DEFAULT.seconds(), 300);
        assert!(MessageAge::try_from(0).is_err());
        assert!(MessageAge::try_from(SHORTEST_MAXIMUM_SECONDS - 1).is_err());
        assert!(MessageAge::try_from(LONGEST_MAXIMUM_SECONDS + 1).is_err());
        assert!(MessageWindow::new(100, 400, 100, MessageAge::DEFAULT).is_ok());
        assert!(MessageWindow::new(100, 401, 100, MessageAge::DEFAULT).is_err());
        assert!(MessageWindow::new(100, 400, 99, MessageAge::DEFAULT).is_err());
        assert!(MessageWindow::new(100, 400, 400, MessageAge::DEFAULT).is_err());
        assert!(MessageWindow::new(100, 100, 100, MessageAge::DEFAULT).is_err());
        assert!(MessageWindow::new(101, 100, 100, MessageAge::DEFAULT).is_err());
        let day = MessageAge::try_from(86_400).unwrap();
        assert!(MessageWindow::new(100, 86_500, 1000, day).is_ok());
    }

    /// The suffix after the intents' text: rent only when the vault pays some, then the vault, the
    /// network, the nonce, and one window line.
    #[test]
    fn the_suffix_names_the_vault_the_network_the_nonce_and_the_window() {
        let nonce = BunkerNonces::opened(&Address([3; 32]), &[4; 32]).lane_nonce(Lane::try_from(0).unwrap());
        let window = MessageWindow::new(1_796_398_000, 1_796_398_300, 1_796_398_000, MessageAge::DEFAULT).unwrap();
        let vault = Address([5; 32]);
        let nothing = BunkerRent { max_lamports: 0, vault: &vault, vault_label: Some("Vault 0") };
        let some = BunkerRent { max_lamports: 2_039_280, vault: &vault, vault_label: Some("Vault 0") };
        let unlabeled = BunkerRent { max_lamports: 2_039_280, vault: &vault, vault_label: None };

        let plain = bunker_message_suffix("devnet", 0, &nonce, window, Some(&nothing), None);
        let rented = bunker_message_suffix("devnet", 0, &nonce, window, Some(&some), None);
        let addressed = bunker_message_suffix("devnet", 0, &nonce, window, Some(&unlabeled), None);

        assert_eq!(
            plain,
            format!(
                "\n\nVault: 0\nNetwork: Devnet\nNonce: {}\nValid: 2026-12-04 15:26:40 to 15:31:40 UTC",
                nonce.text()
            )
        );
        let from_label = "\n\nRent: up to 0.00203928 SOL from \"Vault 0\"\nVault: 0\nNetwork: Devnet\n";
        assert!(rented.starts_with(from_label), "{rented}");
        let from_address =
            format!("\n\nRent: up to 0.00203928 SOL from {}\nVault: 0\nNetwork: Devnet\n", base58(&vault));
        assert!(addressed.starts_with(&from_address), "{addressed}");
    }

    /// Each vault names its index, vault 0 too. So the text of each vault differs.
    #[test]
    fn the_suffix_names_each_vault() {
        let nonce = BunkerNonces::opened(&Address([3; 32]), &[4; 32]).lane_nonce(Lane::try_from(0).unwrap());
        let window = MessageWindow::new(1_796_398_000, 1_796_398_300, 1_796_398_000, MessageAge::DEFAULT).unwrap();
        let suffix = |index| bunker_message_suffix("devnet", index, &nonce, window, None, None);

        assert!(suffix(0).starts_with("\n\nVault: 0\nNetwork: Devnet\n"), "{}", suffix(0));
        assert_ne!(suffix(0), suffix(1));
        assert!(suffix(1).starts_with("\n\nVault: 1\nNetwork: Devnet\n"), "{}", suffix(1));
        assert!(suffix(255).starts_with("\n\nVault: 255\n"));
        assert_ne!(suffix(1), suffix(2));
    }

    /// The open text names the bunker, its vault and the network, so a signature opens no other
    /// bunker and no other cluster's.
    #[test]
    fn the_open_text_names_the_bunker_the_vault_and_the_network() {
        let (bunker, vault) = (Address([6; 32]), Address([5; 32]));
        let text = bunker_open_text("devnet", &bunker, &vault);

        assert_eq!(text, format!("open bunker {} with vault {}\n\nNetwork: Devnet", base58(&bunker), base58(&vault)));
        assert_ne!(text, bunker_open_text("mainnet", &bunker, &vault));
        assert!(crate::offchain::hardware_wallet_shows(&text));
    }

    #[test]
    fn a_window_across_midnight_names_both_dates() {
        let window = MessageWindow::new(1_796_428_700, 1_796_428_900, 1_796_428_700, MessageAge::DEFAULT).unwrap();

        assert_eq!(window.text(), "Valid: 2026-12-04 23:58:20 to 2026-12-05 00:01:40 UTC");
    }

    #[test]
    fn the_lookup_names_its_bunker_and_index_and_requires_zero_reserved_bytes() {
        let mut bytes = [WALLET_LOOKUP_DISCRIMINATOR.as_slice(), &[1], &[7; 32], &[3], &[255], &[0; 5]].concat();
        let lookup = WalletLookup::parse(&bytes).unwrap();
        assert_eq!((lookup.bunker(), lookup.vault_index()), (Address([7; 32]), 3));
        bytes[43] = 1;
        assert!(WalletLookup::parse(&bytes).is_err());
        bytes[43] = 0;
        bytes[47] = 1;
        assert!(WalletLookup::parse(&bytes).is_err());
        bytes[47] = 0;
        assert!(WalletLookup::parse(&bytes[..47]).is_err());
    }

    #[test]
    fn the_longest_age_is_the_bound() {
        assert_eq!(MessageAge::LONGEST, MessageAge::try_from(LONGEST_MAXIMUM_SECONDS).unwrap());
        assert_eq!(MessageAge::DEFAULT.to_le_bytes(), 300u32.to_le_bytes());
    }
}
