use alloc::format;
use alloc::string::String;
use core::num::NonZeroU32;
use sdp_intents_render::{base58, network_name, utc_time};
use sdp_intents_spec::{Address, SpecError};

use crate::nonce::{BadLane, BunkerNonces, EpochNonce, Lane, LaneNonce};

/// How far before the Clock that it reads a text's `Valid from` starts. A load-balanced RPC's nodes
/// can lag one another, and a node behind the one that the planner read still accepts the text.
pub const CLOCK_SKEW_SECONDS: u64 = 30;

pub const WALLET_LOOKUP_DISCRIMINATOR: [u8; 8] = [125, 129, 197, 58, 215, 43, 36, 153];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageAge(NonZeroU32);

impl MessageAge {
    pub const DEFAULT: Self = Self(NonZeroU32::MIN.saturating_add(299));

    pub const fn seconds(self) -> u32 {
        self.0.get()
    }

    pub fn stored(value: u32) -> Self {
        NonZeroU32::new(value).map(Self).unwrap_or(Self::DEFAULT)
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

    fn text(self) -> String {
        format!("\nValid from: {}\nExpires: {}", utc_time(self.issued_at), utc_time(self.expires_at))
    }
}

/// `vault` is the bunker's vault, which acts for the owner.
pub fn bunker_message_suffix(cluster: &str, vault: &Address, nonce: &LaneNonce, window: MessageWindow) -> String {
    format!(
        "\nNetwork: {}\nBunker: {}\n\nNonce: {}{}",
        network_name(cluster),
        base58(vault),
        nonce.text(),
        window.text()
    )
}

/// A settings change moves the epoch, so it cancels every text that has not run.
pub fn bunker_settings_text(
    vault: &Address,
    cluster: &str,
    nonce: &EpochNonce,
    maximum: MessageAge,
    window: MessageWindow,
) -> String {
    format!(
        "set maximum message lifetime to {} seconds for bunker vault {} and cancel every unexecuted text\n\nNetwork: {}\n\nNonce: {}{}",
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

/// A cancel has no window. It stays valid until the nonce that it names moves.
pub fn bunker_cancel_text(vault: &Address, cluster: &str, scope: &CancelScope) -> String {
    let what = match scope {
        CancelScope::All(_) => String::new(),
        CancelScope::Lane(nonce) => format!(" in lane {}", nonce.lane.get()),
    };

    format!(
        "cancel every unexecuted text{what} of bunker vault {}\n\nNetwork: {}\n\nNonce: {}",
        base58(vault),
        network_name(cluster),
        scope.nonce_text()
    )
}

pub struct WalletPolicy<'a> {
    owner: &'a [u8; 32],
    maximum: MessageAge,
}

impl<'a> WalletPolicy<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        if bytes.len() != 48
            || bytes.get(..8) != Some(&WALLET_LOOKUP_DISCRIMINATOR)
            || bytes.get(8) != Some(&1)
            || bytes.get(46..) != Some(&[0; 2])
        {
            return Err(SpecError::UnsupportedVersion);
        }

        let owner = bytes.get(9..41).and_then(|bytes| bytes.first_chunk::<32>()).ok_or(SpecError::Truncated)?;
        let age = bytes.get(42..46).and_then(|bytes| bytes.first_chunk::<4>()).ok_or(SpecError::Truncated)?;

        Ok(Self { owner, maximum: MessageAge::stored(u32::from_le_bytes(*age)) })
    }

    pub fn owner(&self) -> Address {
        Address(*self.owner)
    }

    pub fn maximum(&self) -> MessageAge {
        self.maximum
    }
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<WalletPolicy<'_>>() == 16);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<WalletPolicy<'_>>() == 8);
const _: () = assert!(core::mem::align_of::<WalletPolicy<'_>>() == core::mem::align_of::<usize>());

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn existing_lookups_default_without_a_migration() {
        let mut bytes = [WALLET_LOOKUP_DISCRIMINATOR.as_slice(), &[1], &[7; 32], &[255], &[0; 6]].concat();
        assert_eq!(WalletPolicy::parse(&bytes).unwrap().maximum(), MessageAge::DEFAULT);
        bytes[42..46].copy_from_slice(&86_400u32.to_le_bytes());
        assert_eq!(WalletPolicy::parse(&bytes).unwrap().maximum().seconds(), 86_400);
        assert_eq!(WalletPolicy::parse(&bytes).unwrap().owner(), Address([7; 32]));
        bytes[46] = 1;
        assert!(WalletPolicy::parse(&bytes).is_err());
    }
}
