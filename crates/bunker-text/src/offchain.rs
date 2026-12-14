//! The Solana off-chain message that a wallet may wrap around an owner's text, as the agave proposal
//! `off-chain-message-signing` defines it and the Ledger Solana app signs it. A wallet that signs
//! for a Ledger signs this envelope, not the text. Its signature is then over the preamble and the
//! text. The text is still the whole content, and the leading `0xff` stops a runtime from reading
//! the envelope as a transaction.
//!
//! allow-verbose: a wire format that a client builds bytes from.
//! A request carries the preamble as its wire: the bytes after the signing domain and before the
//! content, without the v0 length. An empty wire is the raw text. The program renders the text
//! itself, and rebuilds the preamble around it from the wire.
//!
//! ```text
//! v0: u8 0, [u8; 32] application domain, u8 format, u8 signer count, [u8; 32] per signer
//! v1: u8 1, u8 signer count, [u8; 32] per signer, sorted ascending and unique
//! ```
//!
//! The signed bytes are `0xff "solana offchain"`, the wire, then for v0 the text's length as a
//! little-endian `u16`, then the text.

#[cfg(not(target_os = "solana"))]
use alloc::vec::Vec;
#[cfg(not(target_os = "solana"))]
use core::fmt;

use bytemuck::{Pod, Zeroable};

pub const SIGNING_DOMAIN: [u8; 16] = *b"\xffsolana offchain";

/// The fixed part of a v0 wire, which the signers follow.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct WireV0 {
    pub version: u8,
    pub application_domain: [u8; 32],
    pub format: u8,
    pub signer_count: u8,
}

const _: () = assert!(core::mem::size_of::<WireV0>() == 35);
const _: () = assert!(core::mem::align_of::<WireV0>() == 1);
const _: () = assert!(core::mem::offset_of!(WireV0, application_domain) == 1);
const _: () = assert!(core::mem::offset_of!(WireV0, format) == 33);
const _: () = assert!(core::mem::offset_of!(WireV0, signer_count) == 34);

/// The fixed part of a v1 wire, which the signers follow.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct WireV1 {
    pub version: u8,
    pub signer_count: u8,
}

const _: () = assert!(core::mem::size_of::<WireV1>() == 2);
const _: () = assert!(core::mem::offset_of!(WireV1, signer_count) == 1);

/// The most bytes of a whole v0 message, preamble and content, in format 0 or 1, and in format 2.
pub const LIMITED_MESSAGE_MAX: usize = 1232;
pub const EXTENDED_MESSAGE_MAX: usize = 65535;

/// The v0 content formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageFormat {
    /// Printable ASCII and line feeds, as the Ledger app checks it, not the strict spec. The format is a display hint.
    RestrictedAscii,
    LimitedUtf8,
    ExtendedUtf8,
}

impl TryFrom<u8> for MessageFormat {
    type Error = EnvelopeError;

    fn try_from(byte: u8) -> Result<Self, EnvelopeError> {
        match byte {
            0 => Ok(Self::RestrictedAscii),
            1 => Ok(Self::LimitedUtf8),
            2 => Ok(Self::ExtendedUtf8),
            other => Err(EnvelopeError::UnknownFormat(other)),
        }
    }
}

#[cfg(not(target_os = "solana"))]
impl From<MessageFormat> for u8 {
    fn from(format: MessageFormat) -> u8 {
        match format {
            MessageFormat::RestrictedAscii => 0,
            MessageFormat::LimitedUtf8 => 1,
            MessageFormat::ExtendedUtf8 => 2,
        }
    }
}

impl MessageFormat {
    /// Whether a whole message of `message_len` bytes with `content` is in this format.
    fn admits(self, message_len: usize, content: &[&[u8]]) -> bool {
        match self {
            Self::RestrictedAscii => {
                message_len <= LIMITED_MESSAGE_MAX && content.iter().all(|piece| piece.iter().all(is_ledger_ascii))
            }
            Self::LimitedUtf8 => message_len <= LIMITED_MESSAGE_MAX && is_utf8(content),
            Self::ExtendedUtf8 => message_len <= EXTENDED_MESSAGE_MAX && is_utf8(content),
        }
    }

    #[cfg(not(target_os = "solana"))]
    fn name(self) -> &'static str {
        match self {
            Self::RestrictedAscii => "format 0 (restricted ASCII)",
            Self::LimitedUtf8 => "format 1 (limited UTF-8)",
            Self::ExtendedUtf8 => "format 2 (extended UTF-8)",
        }
    }
}

/// Printable ASCII or a line feed, as `is_data_ascii` in the Ledger app's `libsol/string_utils.c`.
fn is_ledger_ascii(byte: &u8) -> bool {
    *byte == b'\n' || (0x20..=0x7e).contains(byte)
}

/// A piece that splits a character is refused, though the whole content is UTF-8.
fn is_utf8(content: &[&[u8]]) -> bool {
    content.iter().all(|piece| core::str::from_utf8(piece).is_ok())
}

/// Whether a hardware wallet shows `text` itself. The Ledger Solana app shows printable ASCII and
/// line feeds, and shows any other text only as its hash.
#[cfg(not(target_os = "solana"))]
pub fn hardware_wallet_shows(text: &str) -> bool {
    text.bytes().all(|byte| is_ledger_ascii(&byte))
}

/// The keys that an envelope names as its signers. There is at least one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signers<'a>(&'a [[u8; 32]]);

impl<'a> Signers<'a> {
    fn parse(bytes: &'a [u8], count: u8) -> Result<Self, EnvelopeError> {
        let (keys, rest) = bytes.as_chunks::<32>();

        if count == 0 {
            return Err(EnvelopeError::NoSigners);
        }

        if !rest.is_empty() || keys.len() != usize::from(count) {
            return Err(EnvelopeError::WrongWireLength);
        }

        Ok(Self(keys))
    }

    #[cfg(not(target_os = "solana"))]
    pub fn keys(&self) -> &'a [[u8; 32]] {
        self.0
    }

    fn require(&self, owner: &[u8; 32]) -> Result<(), EnvelopeError> {
        match self.0.contains(owner) {
            true => Ok(()),
            false => Err(EnvelopeError::OwnerNotSigner),
        }
    }
}

/// A v0 header: its wire, and the fields that the wire holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeaderV0<'a> {
    wire: &'a [u8],
    fixed: &'a WireV0,
    format: MessageFormat,
    signers: Signers<'a>,
}

impl<'a> HeaderV0<'a> {
    fn parse(wire: &'a [u8]) -> Result<Self, EnvelopeError> {
        let (fixed, signers) = wire.split_at_checked(size_of::<WireV0>()).ok_or(EnvelopeError::WrongWireLength)?;
        let fixed: &WireV0 = bytemuck::try_from_bytes(fixed).map_err(|_| EnvelopeError::WrongWireLength)?;
        let format = MessageFormat::try_from(fixed.format)?;
        let signers = Signers::parse(signers, fixed.signer_count)?;

        Ok(Self { wire, fixed, format, signers })
    }

    #[cfg(not(target_os = "solana"))]
    pub fn application_domain(&self) -> &'a [u8; 32] {
        &self.fixed.application_domain
    }

    #[cfg(not(target_os = "solana"))]
    pub fn format(&self) -> MessageFormat {
        self.format
    }

    pub fn signers(&self) -> Signers<'a> {
        self.signers
    }
}

/// A v1 header: its wire, and the signers that the wire holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeaderV1<'a> {
    wire: &'a [u8],
    signers: Signers<'a>,
}

impl<'a> HeaderV1<'a> {
    fn parse(wire: &'a [u8]) -> Result<Self, EnvelopeError> {
        let (fixed, signers) = wire.split_at_checked(size_of::<WireV1>()).ok_or(EnvelopeError::WrongWireLength)?;
        let fixed: &WireV1 = bytemuck::try_from_bytes(fixed).map_err(|_| EnvelopeError::WrongWireLength)?;
        let signers = Signers::parse(signers, fixed.signer_count)?;
        let sorted = signers.0.windows(2).all(|pair| matches!(pair, [left, right] if left < right));

        match sorted {
            true => Ok(Self { wire, signers }),
            false => Err(EnvelopeError::UnsortedSigners),
        }
    }

    pub fn signers(&self) -> Signers<'a> {
        self.signers
    }
}

/// How the owner signed a text: the raw text, or the text in an off-chain message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignedForm<'a> {
    Text,
    OffchainV0(HeaderV0<'a>),
    OffchainV1(HeaderV1<'a>),
}

impl<'a> SignedForm<'a> {
    /// The form of a request's wire. The wire holds no content, so the form is not yet checked
    /// against a text: [`Self::preamble`] does that.
    pub fn parse(wire: &'a [u8]) -> Result<Self, EnvelopeError> {
        match wire.first() {
            None => Ok(Self::Text),
            Some(0) => HeaderV0::parse(wire).map(Self::OffchainV0),
            Some(1) => HeaderV1::parse(wire).map(Self::OffchainV1),
            Some(version) => Err(EnvelopeError::UnknownVersion(*version)),
        }
    }

    /// The form of the bytes that a wallet signed for `text`: the text itself, or an off-chain
    /// message whose content is the text and whose signers include `owner`.
    #[cfg(not(target_os = "solana"))]
    pub fn of_signed(signed: &'a [u8], text: &str, owner: &[u8; 32]) -> Result<Self, EnvelopeError> {
        if signed == text.as_bytes() {
            return Ok(Self::Text);
        }

        let rest = signed.strip_prefix(&SIGNING_DOMAIN).ok_or(EnvelopeError::NotAnEnvelope)?;
        let (wire, after) = rest.split_at_checked(wire_len(rest)?).ok_or(EnvelopeError::WrongWireLength)?;
        let form = Self::parse(wire)?;
        let content = match form {
            Self::Text => return Err(EnvelopeError::WrongWireLength),
            Self::OffchainV0(_) => {
                let (length, content) = after.split_first_chunk::<2>().ok_or(EnvelopeError::WrongWireLength)?;
                match usize::from(u16::from_le_bytes(*length)) == content.len() {
                    true => content,
                    false => return Err(EnvelopeError::WrongContentLength),
                }
            }
            Self::OffchainV1(_) => after,
        };

        if content != text.as_bytes() {
            return Err(EnvelopeError::OtherText);
        }

        form.preamble(owner, &[content])?;

        Ok(form)
    }

    #[cfg(not(target_os = "solana"))]
    pub fn wire(&self) -> &'a [u8] {
        match self {
            Self::Text => &[],
            Self::OffchainV0(header) => header.wire,
            Self::OffchainV1(header) => header.wire,
        }
    }

    /// The bytes that `owner` signed before `content`, once the form is checked against it: the
    /// owner is a signer, and the content fits the version and the format. `content` is the text
    /// in pieces, such as the registry's part and the program's suffix.
    pub fn preamble(&self, owner: &[u8; 32], content: &[&[u8]]) -> Result<Preamble<'a>, EnvelopeError> {
        let content_len = content.iter().try_fold(0usize, |len, piece| len.checked_add(piece.len()));
        let content_len = content_len.ok_or(EnvelopeError::TooLong)?;

        if content_len == 0 {
            return Err(EnvelopeError::EmptyText);
        }

        match self {
            Self::Text => Ok(Preamble::Text),
            Self::OffchainV0(header) => {
                header.signers.require(owner)?;
                let length = u16::try_from(content_len).map_err(|_| EnvelopeError::TooLong)?.to_le_bytes();
                let message_len = SIGNING_DOMAIN
                    .len()
                    .checked_add(header.wire.len())
                    .and_then(|len| len.checked_add(length.len()))
                    .and_then(|len| len.checked_add(content_len))
                    .ok_or(EnvelopeError::TooLong)?;

                match header.format.admits(message_len, content) {
                    true => Ok(Preamble::V0 { wire: header.wire, length }),
                    false => Err(EnvelopeError::NotInFormat(header.format)),
                }
            }
            Self::OffchainV1(header) => {
                header.signers.require(owner)?;

                match is_utf8(content) {
                    true => Ok(Preamble::V1 { wire: header.wire }),
                    false => Err(EnvelopeError::NotUtf8),
                }
            }
        }
    }
}

/// The wire of a v0 header. [`SignedForm::parse`] checks it.
#[cfg(not(target_os = "solana"))]
pub fn v0_wire(application_domain: &[u8; 32], format: MessageFormat, signers: &[[u8; 32]]) -> Vec<u8> {
    let count = u8::try_from(signers.len()).unwrap_or(u8::MAX);
    let fixed =
        WireV0 { version: 0, application_domain: *application_domain, format: format.into(), signer_count: count };

    [bytemuck::bytes_of(&fixed), signers.as_flattened()].concat()
}

/// The wire of a v1 header. [`SignedForm::parse`] checks it.
#[cfg(not(target_os = "solana"))]
pub fn v1_wire(signers: &[[u8; 32]]) -> Vec<u8> {
    let count = u8::try_from(signers.len()).unwrap_or(u8::MAX);

    [bytemuck::bytes_of(&WireV1 { version: 1, signer_count: count }), signers.as_flattened()].concat()
}

/// The length of the wire at the start of `rest`, from its version and its signer count.
#[cfg(not(target_os = "solana"))]
fn wire_len(rest: &[u8]) -> Result<usize, EnvelopeError> {
    let (fixed, count) = match rest.first() {
        Some(0) => (size_of::<WireV0>(), rest.get(core::mem::offset_of!(WireV0, signer_count))),
        Some(1) => (size_of::<WireV1>(), rest.get(core::mem::offset_of!(WireV1, signer_count))),
        Some(version) => return Err(EnvelopeError::UnknownVersion(*version)),
        None => return Err(EnvelopeError::WrongWireLength),
    };
    let count = count.ok_or(EnvelopeError::WrongWireLength)?;

    usize::from(*count).checked_mul(32).and_then(|signers| signers.checked_add(fixed)).ok_or(EnvelopeError::TooLong)
}

/// The signed bytes before the content, in the three pieces of [`Self::pieces`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preamble<'a> {
    Text,
    V0 { wire: &'a [u8], length: [u8; 2] },
    V1 { wire: &'a [u8] },
}

impl Preamble<'_> {
    /// The signing domain, the wire, and the v0 length. Each is empty where the form has none.
    pub fn pieces(&self) -> [&[u8]; 3] {
        match self {
            Self::Text => [&[], &[], &[]],
            Self::V0 { wire, length } => [&SIGNING_DOMAIN, wire, length],
            Self::V1 { wire } => [&SIGNING_DOMAIN, wire, &[]],
        }
    }

    /// The whole message that the owner signed.
    #[cfg(not(target_os = "solana"))]
    pub fn message(&self, content: &[&[u8]]) -> Vec<u8> {
        self.pieces().iter().chain(content).flat_map(|piece| piece.iter().copied()).collect()
    }
}

/// Why a wire or a signed message is not an envelope of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvelopeError {
    UnknownVersion(u8),
    UnknownFormat(u8),
    NoSigners,
    UnsortedSigners,
    WrongWireLength,
    WrongContentLength,
    OwnerNotSigner,
    EmptyText,
    TooLong,
    NotInFormat(MessageFormat),
    NotUtf8,
    NotAnEnvelope,
    OtherText,
}

#[cfg(not(target_os = "solana"))]
impl fmt::Display for EnvelopeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownVersion(version) => write!(formatter, "an off-chain message of version {version}"),
            Self::UnknownFormat(format) => write!(formatter, "an off-chain message v0 in format {format}"),
            Self::NoSigners => formatter.write_str("an off-chain message with no signers"),
            Self::UnsortedSigners => formatter.write_str("an off-chain message v1 with unsorted signers"),
            Self::WrongWireLength => formatter.write_str("an off-chain message with a truncated header"),
            Self::WrongContentLength => formatter.write_str("an off-chain message whose length is not its text's"),
            Self::OwnerNotSigner => formatter.write_str("an off-chain message that does not name the owner"),
            Self::EmptyText => formatter.write_str("an off-chain message with no text"),
            Self::TooLong => formatter.write_str("an off-chain message too long for its header"),
            Self::NotInFormat(format) => {
                write!(formatter, "an off-chain message v0 in {} that its text does not fit", format.name())
            }
            Self::NotUtf8 => formatter.write_str("an off-chain message v1 whose text is not UTF-8"),
            Self::NotAnEnvelope => formatter.write_str("bytes that are neither the text nor an off-chain message"),
            Self::OtherText => formatter.write_str("an off-chain message of another text"),
        }
    }
}

#[cfg(test)]
mod tests;
