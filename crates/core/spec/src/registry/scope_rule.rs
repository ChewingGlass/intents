//! The rules of a scope, which limit the intents that a wallet runs.
//!
//! A rule is one line in readable form, such as `interface:solana.org/token.transfer@^1`, and its
//! key. The key hashes the rule from the values that a registry version account holds: the
//! organization's account and the SHA-256 of the name. A program compares an implementation's
//! version account with the keys and reads no name.

use core::fmt;

use crate::registry::scope::EntryEffect;
use crate::wire::code::wire_code;
use crate::wire::{DocumentIdV1, PodU16, SemverV1};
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

wire_code! {
    /// The kind byte of a rule, which also starts its key's hash input.
    pub enum ScopeKind {
        Organization = 1,
        Interface = 2,
        Implementation = 3,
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
    Implementation { organization: &'a str, name: &'a str, version: SemverV1 },
}

impl<'a> ScopeRule<'a> {
    /// Accepts only the canonical form, so one rule has one name.
    pub fn parse(text: &'a str) -> Result<Self, ScopeError> {
        let rule = Self::parse_any(text)?;
        let mut unprinted = Unprinted(text);
        let prints_text = fmt::write(&mut unprinted, format_args!("{rule}")).is_ok() && unprinted.0.is_empty();

        prints_text.then_some(rule).ok_or(ScopeError::NotCanonical)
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
            Self::Interface { name, major, .. } => {
                interface_key::<H>(publisher, &H::sha256(&[name.as_bytes()]), *major)
            }
            Self::Implementation { name, version, .. } => {
                implementation_key::<H>(publisher, &H::sha256(&[name.as_bytes()]), *version)
            }
        }
    }
}

/// The part of a text that a value did not print yet. A write that differs from it fails.
struct Unprinted<'a>(&'a str);

impl fmt::Write for Unprinted<'_> {
    fn write_str(&mut self, printed: &str) -> fmt::Result {
        self.0 = self.0.strip_prefix(printed).ok_or(fmt::Error)?;

        Ok(())
    }
}

impl fmt::Display for ScopeRule<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Organization { organization } => write!(f, "org:{organization}"),
            Self::Interface { organization, name, major } => write!(f, "interface:{organization}/{name}@^{major}"),
            Self::Implementation { organization, name, version } => write!(f, "impl:{organization}/{name}@{version}"),
        }
    }
}

/// How the text of a scope entry starts. An allow entry has no prefix. A restriction starts with
/// `limit:` when it has limits and with `deny:` when it has none. The rule follows the prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryPrefix {
    Allow,
    Limit,
    Deny,
}

impl EntryPrefix {
    /// The prefix of `text`, and the text after it.
    pub fn split(text: &str) -> (Self, &str) {
        [Self::Limit, Self::Deny]
            .into_iter()
            .find_map(|prefix| text.strip_prefix(prefix.text()).map(|rest| (prefix, rest)))
            .unwrap_or((Self::Allow, text))
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Allow => "",
            Self::Limit => "limit:",
            Self::Deny => "deny:",
        }
    }

    pub fn effect(self) -> EntryEffect {
        match self {
            Self::Allow => EntryEffect::Allow,
            Self::Limit | Self::Deny => EntryEffect::Restrict,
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

    let [major, minor, patch] = [number(major)?, number(minor)?, number(patch)?].map(PodU16::new);
    let version = SemverV1 { major, minor, patch };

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
    H::sha256(&[SCOPE_KEY_TAG, &[ScopeKind::Organization.code()], &publisher.0])
}

pub fn interface_key<H: NameHasher>(publisher: &Address, name_hash: &[u8; 32], major: u16) -> [u8; 32] {
    H::sha256(&[SCOPE_KEY_TAG, &[ScopeKind::Interface.code()], &publisher.0, name_hash, &major.to_le_bytes()])
}

pub fn implementation_key<H: NameHasher>(publisher: &Address, name_hash: &[u8; 32], version: SemverV1) -> [u8; 32] {
    let SemverV1 { major, minor, patch } = version;

    H::sha256(&[
        SCOPE_KEY_TAG,
        &[ScopeKind::Implementation.code()],
        &publisher.0,
        name_hash,
        &major.get().to_le_bytes(),
        &minor.get().to_le_bytes(),
        &patch.get().to_le_bytes(),
    ])
}

/// The keys that permit an implementation: its organization, the interface that it implements at
/// that major version, and itself. `implementation` and `implements` come from the implementation's
/// registry version account. Each key is hashed when the walk reaches it.
pub fn candidate_keys<'a, H: NameHasher>(
    implementation: &'a DocumentIdV1,
    implements: &'a DocumentIdV1,
) -> impl Iterator<Item = [u8; 32]> + 'a {
    let organization = || organization_key::<H>(&implementation.publisher);
    let interface = || interface_key::<H>(&implements.publisher, &implements.name_hash, implements.version.major.get());
    let exact =
        || implementation_key::<H>(&implementation.publisher, &implementation.name_hash, implementation.version);

    core::iter::once_with(organization).chain(core::iter::once_with(interface)).chain(core::iter::once_with(exact))
}

#[cfg(test)]
mod tests;
