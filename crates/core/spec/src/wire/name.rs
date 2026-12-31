//! A document's name and its id. Every seed and address uses the name's hash, and every message
//! prints the name, so a reader takes the name only as a [`DocumentName`], which is bound to the
//! hash.

#[cfg(not(target_os = "solana"))]
use alloc::string::String;
use core::fmt;

use crate::registry::is_id_part;
#[cfg(not(target_os = "solana"))]
use crate::time::push_integer;
use crate::time::Decimal;
use crate::wire::{DocumentIdV1, SemverV1};
use crate::SpecError;

/// SHA-256 of the parts in order. The spec has no hash of its own, so that it stays free of
/// dependencies: a program passes the syscall, and offchain code passes `sha2`.
pub trait NameHasher {
    fn sha256(parts: &[&[u8]]) -> [u8; 32];
}

/// A name that is an id part and hashes to its document's `name_hash`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentName<'a>(&'a str);

impl<'a> DocumentName<'a> {
    pub fn bind<H: NameHasher>(name: &'a [u8], id: &DocumentIdV1) -> Result<Self, SpecError> {
        let name = check_id_part(name)?;

        match H::sha256(&[name.as_bytes()]) == id.name_hash {
            true => Ok(Self(name)),
            false => Err(SpecError::NameMismatch),
        }
    }

    pub fn as_str(&self) -> &'a str {
        self.0
    }
}

impl fmt::Display for DocumentName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// `organization/name@major.minor.patch`, the line of a text that names one document. The longest
/// version, `65535.65535.65535`, has 17 bytes.
#[cfg(not(target_os = "solana"))]
pub fn id_text(organization: &str, name: &str, version: &SemverV1) -> String {
    let mut text = String::with_capacity(organization.len().saturating_add(name.len()).saturating_add(19));

    text.extend([organization, "/", name, "@"]);
    push_integer(&mut text, version.major.get().into(), 1);
    text.push('.');
    push_integer(&mut text, version.minor.get().into(), 1);
    text.push('.');
    push_integer(&mut text, version.patch.get().into(), 1);

    text
}

/// Whether `text` is [`id_text`] of the parts.
pub(crate) fn is_id_text(text: &str, organization: &str, name: &str, version: &SemverV1) -> bool {
    let decimals = [version.major, version.minor, version.patch].map(|part| Decimal::of(part.get().into(), 1));
    let [major, minor, patch] = decimals.each_ref().map(Decimal::as_bytes);
    let parts = [organization.as_bytes(), b"/", name.as_bytes(), b"@", major, b".", minor, b".", patch];

    parts.iter().try_fold(text.as_bytes(), |rest, part| rest.strip_prefix(*part)).is_some_and(<[u8]>::is_empty)
}

/// A name that can be part of an id. `parse` checks it for every document, and
/// [`DocumentName::bind`] also checks its hash.
#[inline]
pub(crate) fn check_id_part(name: &[u8]) -> Result<&str, SpecError> {
    if !is_id_part(name) {
        return Err(SpecError::NameMismatch);
    }

    core::str::from_utf8(name).map_err(|_| SpecError::NameMismatch)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::wire::PodU16;

    proptest! {
        #[test]
        fn a_text_is_the_id_text_exactly_when_it_equals_it(
            organization in "[a-z.]{1,8}",
            name in "[a-z.]{1,8}",
            [major, minor, patch] in any::<[u16; 3]>(),
            other in "[a-z./@0-9]{0,24}",
            at in any::<prop::sample::Index>(),
            character in "[a-z./@0-9]",
        ) {
            let version = SemverV1 { major: PodU16::new(major), minor: PodU16::new(minor), patch: PodU16::new(patch) };
            let id = id_text(&organization, &name, &version);
            let is_id = |text: &str| is_id_text(text, &organization, &name, &version);

            let longer = alloc::format!("{id}0");
            let in_organization = alloc::format!("{organization}/{other}");
            let at = at.index(id.len());
            let replaced = [id.get(..at).unwrap(), &character, id.get(at.saturating_add(1)..).unwrap()].concat();
            let inserted = [id.get(..at).unwrap(), &character, id.get(at..).unwrap()].concat();

            prop_assert!(is_id(&id));
            prop_assert!(!is_id(&longer));
            prop_assert!(!is_id(id.get(..id.len().saturating_sub(1)).unwrap_or_default()));
            prop_assert_eq!(is_id(&other), other == id);
            prop_assert_eq!(is_id(&in_organization), in_organization == id);
            prop_assert_eq!(is_id(&replaced), replaced == id);
            prop_assert!(!is_id(&inserted));
        }
    }
}
