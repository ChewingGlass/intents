//! A compact invocation omits the portable intent header and document IDs. The version accounts
//! supply the IDs. Account references replace matching 32-byte values. Expansion constructs the
//! existing registry check ABI.

use alloc::vec::Vec;
use core::mem::{offset_of, size_of};

use bytemuck::bytes_of;

use super::account_refs::{encode, expand_references};
use super::passed_span::PassedSpan;
use crate::wire::{DocumentHeaderV1, DocumentIdV1, DocumentKind};
use crate::{Address, ImplementationDoc, Intent, IntentDoc, InterfaceDoc, SpecError};

pub(crate) const MAX_EXPANDED_CHECK: usize = 8192;

pub const VERSION_DOCUMENT_OFFSET: usize = 22;

/// A compact invocation keeps the intent from `flags` to its end. The header and the two IDs come
/// before `flags`, and expansion writes them again.
const AFTER_IDS: usize = offset_of!(IntentDoc, flags);
const ID_OFFSET: usize = offset_of!(InterfaceDoc, id);

const _: () = {
    assert!(offset_of!(IntentDoc, interface) == DocumentHeaderV1::LEN);
    assert!(follows(offset_of!(IntentDoc, interface), offset_of!(IntentDoc, implementation)));
    assert!(follows(offset_of!(IntentDoc, implementation), AFTER_IDS));
    assert!(offset_of!(ImplementationDoc, id) == ID_OFFSET);
};

/// Whether the field at `next` starts where a `DocumentIdV1` at `id` ends.
const fn follows(id: usize, next: usize) -> bool {
    matches!(id.checked_add(size_of::<DocumentIdV1>()), Some(end) if end == next)
}

/// The id of an interface or an implementation document.
pub fn document_id(document: &[u8]) -> Result<&DocumentIdV1, SpecError> {
    let id = document.get(ID_OFFSET..).and_then(|bytes| bytes.get(..size_of::<DocumentIdV1>()));

    id.and_then(|id| bytemuck::try_from_bytes(id).ok()).ok_or(SpecError::Truncated)
}

pub struct VersionIds<'a> {
    pub interface: &'a DocumentIdV1,
    pub implementation: &'a DocumentIdV1,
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
    if Intent::parse(intent)?.fixed().header != DocumentHeaderV1::new(DocumentKind::Intent, intent.len())? {
        return Err(SpecError::UnsupportedVersion);
    }

    let after_ids = intent.get(AFTER_IDS..).ok_or(SpecError::Truncated)?;
    let after_ids_len = u16::try_from(after_ids.len()).map_err(|_| SpecError::TooLarge)?.to_le_bytes();
    let compact = join(&[&after_ids_len, after_ids], args)?;

    encode(&compact, accounts)
}

pub struct Invocation {
    bytes: Vec<u8>,
    after_ids_len: usize,
}

impl Invocation {
    pub fn decode(bytes: &[u8], accounts: &[Address]) -> Result<Self, SpecError> {
        let bytes = expand_references(bytes, accounts)?;
        let [a, b] = *bytes.first_chunk::<2>().ok_or(SpecError::Truncated)?;
        let after_ids_len = usize::from(u16::from_le_bytes([a, b]));
        let decoded = Self { bytes, after_ids_len };
        decoded.intent_after_ids()?;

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
        let after_ids = self.intent_after_ids()?;
        let intent_len = AFTER_IDS.checked_add(after_ids.len()).ok_or(SpecError::TooLarge)?;
        let length = u32::try_from(intent_len).map_err(|_| SpecError::TooLarge)?.to_le_bytes();
        let header = DocumentHeaderV1::new(DocumentKind::Intent, intent_len)?;
        let interface = bytes_of(ids.interface);
        let implementation = bytes_of(ids.implementation);

        join(&[discriminator.as_slice(), &length, bytes_of(&header), interface, implementation, after_ids], args)
    }

    fn intent_after_ids(&self) -> Result<&[u8], SpecError> {
        let end = self.after_ids_len.checked_add(2).ok_or(SpecError::TooLarge)?;

        self.bytes.get(2..end).ok_or(SpecError::Truncated)
    }

    fn args(&self) -> Result<&[u8], SpecError> {
        let start = self.after_ids_len.checked_add(2).ok_or(SpecError::TooLarge)?;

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
