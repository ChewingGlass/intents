//! The rules of a scope, which limit the intents that a wallet runs.
//!
//! A rule is one line in readable form, such as `interface:chewing.glass/token.transfer@^1`, and its
//! key. The key hashes the rule from the values that a registry version account holds: the
//! organization's account and the SHA-256 of the name. A program compares an implementation's
//! version account with the keys and reads no name.

use alloc::string::ToString;
use core::fmt;

use crate::wire::DocumentIdV1;
use crate::{is_id_part, Address, NameHasher};

/// The domain of every scope key. A key hashes it, the kind, the organization's account, the
/// SHA-256 of the name, and the version rule as little-endian `u16`s.
const SCOPE_KEY_TAG: &[u8] = b"intents-bunker/scope/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeError {
    /// The text is not `org:`, `interface:` or `impl:` and a valid id.
    BadName,
    /// The text names a valid rule in another form, such as a version with a leading zero.
    NotCanonical,
}

/// A version of an implementation, such as `1.0.4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

/// The kind byte of a rule, which also starts its key's hash input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Organization,
    Interface,
    Implementation,
}

impl ScopeKind {
    pub fn get(self) -> u8 {
        match self {
            Self::Organization => 1,
            Self::Interface => 2,
            Self::Implementation => 3,
        }
    }
}

/// One rule of a scope, in the form that the owner reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeRule<'a> {
    /// `org:<organization>`: every implementation that the organization publishes.
    Organization { organization: &'a str },
    /// `interface:<organization>/<name>@^<major>`: every implementation of one interface at one
    /// major version.
    Interface { organization: &'a str, name: &'a str, major: u16 },
    /// `impl:<organization>/<name>@<major>.<minor>.<patch>`: one implementation version.
    Implementation { organization: &'a str, name: &'a str, version: ExactVersion },
}

impl<'a> ScopeRule<'a> {
    /// Accepts only the canonical form, so one rule has one name.
    pub fn parse(text: &'a str) -> Result<Self, ScopeError> {
        let rule = Self::parse_any(text)?;
        if rule.to_string() != text {
            return Err(ScopeError::NotCanonical);
        }

        Ok(rule)
    }

    fn parse_any(text: &'a str) -> Result<Self, ScopeError> {
        if let Some(organization) = text.strip_prefix("org:") {
            return Ok(Self::Organization { organization: id_part(organization)? });
        }

        if let Some(rest) = text.strip_prefix("interface:") {
            let (organization, rest) = rest.split_once('/').ok_or(ScopeError::BadName)?;
            let (name, major) = rest.split_once("@^").ok_or(ScopeError::BadName)?;

            return Ok(Self::Interface {
                organization: id_part(organization)?,
                name: id_part(name)?,
                major: number(major)?,
            });
        }

        implementation(text.strip_prefix("impl:").ok_or(ScopeError::BadName)?)
    }

    pub fn kind(&self) -> ScopeKind {
        match self {
            Self::Organization { .. } => ScopeKind::Organization,
            Self::Interface { .. } => ScopeKind::Interface,
            Self::Implementation { .. } => ScopeKind::Implementation,
        }
    }

    /// The organization, whose registry account (`["org", SHA-256 of the organization]`) the
    /// key names.
    pub fn organization(&self) -> &'a str {
        match self {
            Self::Organization { organization }
            | Self::Interface { organization, .. }
            | Self::Implementation { organization, .. } => organization,
        }
    }

    /// The key, with `publisher` the registry account of [`Self::organization`].
    pub fn key<H: NameHasher>(&self, publisher: &Address) -> [u8; 32] {
        match self {
            Self::Organization { .. } => organization_key::<H>(publisher),
            Self::Interface { name, major, .. } => interface_key::<H>(publisher, &H::sha256(name.as_bytes()), *major),
            Self::Implementation { name, version, .. } => {
                implementation_key::<H>(publisher, &H::sha256(name.as_bytes()), *version)
            }
        }
    }
}

impl fmt::Display for ScopeRule<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Organization { organization } => write!(f, "org:{organization}"),
            Self::Interface { organization, name, major } => write!(f, "interface:{organization}/{name}@^{major}"),
            Self::Implementation { organization, name, version } => {
                write!(f, "impl:{organization}/{name}@{}.{}.{}", version.major, version.minor, version.patch)
            }
        }
    }
}

/// `<organization>/<name>@<major>.<minor>.<patch>`. A range such as `^1` refuses.
fn implementation(text: &str) -> Result<ScopeRule<'_>, ScopeError> {
    let (organization, rest) = text.split_once('/').ok_or(ScopeError::BadName)?;
    let (name, version) = rest.split_once('@').ok_or(ScopeError::BadName)?;
    let mut parts = version.split('.');
    let (Some(major), Some(minor), Some(patch), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(ScopeError::BadName);
    };
    let version = ExactVersion { major: number(major)?, minor: number(minor)?, patch: number(patch)? };

    Ok(ScopeRule::Implementation { organization: id_part(organization)?, name: id_part(name)?, version })
}

fn id_part(part: &str) -> Result<&str, ScopeError> {
    match is_id_part(part.as_bytes()) {
        true => Ok(part),
        false => Err(ScopeError::BadName),
    }
}

/// A decimal `u16`. [`ScopeRule::parse`] refuses a leading zero, because the rule then prints
/// another text.
fn number(digits: &str) -> Result<u16, ScopeError> {
    match !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
        true => digits.parse().map_err(|_| ScopeError::BadName),
        false => Err(ScopeError::BadName),
    }
}

pub fn organization_key<H: NameHasher>(publisher: &Address) -> [u8; 32] {
    hash::<H>(&[SCOPE_KEY_TAG, &[ScopeKind::Organization.get()], &publisher.0])
}

pub fn interface_key<H: NameHasher>(publisher: &Address, name_hash: &[u8; 32], major: u16) -> [u8; 32] {
    hash::<H>(&[SCOPE_KEY_TAG, &[ScopeKind::Interface.get()], &publisher.0, name_hash, &major.to_le_bytes()])
}

pub fn implementation_key<H: NameHasher>(publisher: &Address, name_hash: &[u8; 32], version: ExactVersion) -> [u8; 32] {
    let ExactVersion { major, minor, patch } = version;

    hash::<H>(&[
        SCOPE_KEY_TAG,
        &[ScopeKind::Implementation.get()],
        &publisher.0,
        name_hash,
        &major.to_le_bytes(),
        &minor.to_le_bytes(),
        &patch.to_le_bytes(),
    ])
}

fn exact_version(id: &DocumentIdV1) -> ExactVersion {
    ExactVersion { major: id.version.major.get(), minor: id.version.minor.get(), patch: id.version.patch.get() }
}

/// The keys that permit an implementation: its organization, the interface that it implements at
/// that major version, and itself. `implementation` and `implements` come from the implementation's
/// registry version account.
pub fn candidate_keys<H: NameHasher>(implementation: &DocumentIdV1, implements: &DocumentIdV1) -> [[u8; 32]; 3] {
    [
        organization_key::<H>(&implementation.publisher),
        interface_key::<H>(&implements.publisher, &implements.name_hash, implements.version.major.get()),
        implementation_key::<H>(&implementation.publisher, &implementation.name_hash, exact_version(implementation)),
    ]
}

/// The longest hash input: the tag, the kind, the organization's account, the name hash and three
/// `u16` version parts.
const KEY_INPUT_MAX: usize = SCOPE_KEY_TAG.len() + 1 + 32 + 32 + 3 * 2;

/// Hashes the parts joined. A key input fits `KEY_INPUT_MAX`, so the join needs no allocation.
fn hash<H: NameHasher>(parts: &[&[u8]]) -> [u8; 32] {
    let mut joined = [0u8; KEY_INPUT_MAX];
    let len =
        parts.iter().flat_map(|part| part.iter()).zip(joined.iter_mut()).map(|(byte, slot)| *slot = *byte).count();

    H::sha256(joined.get(..len).unwrap_or_default())
}

#[cfg(test)]
mod tests;
