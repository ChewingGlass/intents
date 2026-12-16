//! A compact invocation omits the portable intent header and document IDs. The version accounts
//! supply the IDs. Account references replace matching 32-byte values. Expansion constructs the
//! existing registry check ABI.

use alloc::vec::Vec;

use super::account_refs::{encode, expand_references};
use super::passed_span::PassedSpan;
use crate::wire::{DocumentHeaderV1, DocumentIdV1, DocumentKind};
use crate::{Address, ImplementationDoc, Intent, IntentDoc, InterfaceDoc, SpecError};

pub(crate) const MAX_EXPANDED_CHECK: usize = 8192;

pub const VERSION_DOCUMENT_OFFSET: usize = 22;
const ID_LEN: usize = 70;
const INTENT_PREFIX_LEN: usize = 148;
const _: () = {
    assert!(core::mem::size_of::<DocumentIdV1>() == ID_LEN);
    assert!(DocumentHeaderV1::LEN == 8);
    assert!(core::mem::offset_of!(IntentDoc, flags) == INTENT_PREFIX_LEN);
    assert!(core::mem::offset_of!(InterfaceDoc, id) == DocumentHeaderV1::LEN);
    assert!(core::mem::offset_of!(ImplementationDoc, id) == DocumentHeaderV1::LEN);
};

/// The id of an interface or an implementation document, which follows its header.
pub fn document_id(document: &[u8]) -> Result<&[u8; ID_LEN], SpecError> {
    document.get(DocumentHeaderV1::LEN..).and_then(|bytes| bytes.first_chunk()).ok_or(SpecError::Truncated)
}

pub struct VersionIds<'a> {
    pub interface: &'a [u8; ID_LEN],
    pub implementation: &'a [u8; ID_LEN],
}

pub(crate) struct CheckParts<'a> {
    pub(crate) intent: &'a [u8],
    pub(crate) args: &'a [u8],
}

impl<'a> CheckParts<'a> {
    pub(crate) fn read(check: &'a [u8]) -> Result<Self, SpecError> {
        if check.len() > MAX_EXPANDED_CHECK {
            return Err(SpecError::TooLarge);
        }

        let rest = check.get(8..).ok_or(SpecError::Truncated)?;
        let (length, rest) = rest.split_first_chunk::<4>().ok_or(SpecError::Truncated)?;
        let length = usize::try_from(u32::from_le_bytes(*length)).map_err(|_| SpecError::TooLarge)?;
        let (intent, args) = rest.split_at_checked(length).ok_or(SpecError::Truncated)?;

        Ok(Self { intent, args })
    }
}

pub(crate) fn compact_parts(intent: &[u8], args: &[&[u8]], accounts: &[Address]) -> Result<Vec<u8>, SpecError> {
    Intent::parse(intent)?;
    let tail = intent.get(INTENT_PREFIX_LEN..).ok_or(SpecError::Truncated)?;

    if intent.get(..DocumentHeaderV1::LEN) != Some(header(intent.len())?.as_slice()) {
        return Err(SpecError::UnsupportedVersion);
    }

    let tail_len = u16::try_from(tail.len()).map_err(|_| SpecError::TooLarge)?.to_le_bytes();
    let compact = join(&[&tail_len, tail], args)?;

    encode(&compact, accounts)
}

pub struct Invocation {
    bytes: Vec<u8>,
    tail_len: usize,
}

impl Invocation {
    pub fn decode(bytes: &[u8], accounts: &[Address]) -> Result<Self, SpecError> {
        let bytes = expand_references(bytes, accounts)?;
        let [a, b] = *bytes.first_chunk::<2>().ok_or(SpecError::Truncated)?;
        let tail_len = usize::from(u16::from_le_bytes([a, b]));
        let decoded = Self { bytes, tail_len };
        decoded.tail()?;

        Ok(decoded)
    }

    pub fn passed_span(&self) -> Result<PassedSpan<'_>, SpecError> {
        PassedSpan::new(self, self.args()?)
    }

    pub(crate) fn expand_with(
        &self,
        ids: VersionIds<'_>,
        discriminator: &[u8; 8],
        args: &[&[u8]],
    ) -> Result<Vec<u8>, SpecError> {
        let tail = self.tail()?;
        let intent_len = INTENT_PREFIX_LEN.checked_add(tail.len()).ok_or(SpecError::TooLarge)?;
        let length = u32::try_from(intent_len).map_err(|_| SpecError::TooLarge)?.to_le_bytes();

        join(&[discriminator.as_slice(), &length, &header(intent_len)?, ids.interface, ids.implementation, tail], args)
    }

    fn tail(&self) -> Result<&[u8], SpecError> {
        let end = self.tail_len.checked_add(2).ok_or(SpecError::TooLarge)?;

        self.bytes.get(2..end).ok_or(SpecError::Truncated)
    }

    fn args(&self) -> Result<&[u8], SpecError> {
        let start = self.tail_len.checked_add(2).ok_or(SpecError::TooLarge)?;

        self.bytes.get(start..).ok_or(SpecError::Truncated)
    }
}

fn join(prefix: &[&[u8]], args: &[&[u8]]) -> Result<Vec<u8>, SpecError> {
    let parts = prefix.iter().chain(args);
    let len = parts.clone().try_fold(0usize, |len, bytes| len.checked_add(bytes.len()).ok_or(SpecError::TooLarge))?;

    if len > MAX_EXPANDED_CHECK {
        return Err(SpecError::TooLarge);
    }

    let mut bytes = Vec::with_capacity(len);
    for part in parts {
        bytes.extend_from_slice(part);
    }

    Ok(bytes)
}

fn header(intent_len: usize) -> Result<[u8; DocumentHeaderV1::LEN], SpecError> {
    let DocumentHeaderV1 { magic: [m0, m1, m2, m3], version, kind, body_len } =
        DocumentHeaderV1::new(DocumentKind::Intent, intent_len)?;
    let [low, high] = body_len.get().to_le_bytes();
    let [kind] = kind.to_bytes();

    Ok([m0, m1, m2, m3, version, kind, low, high])
}
