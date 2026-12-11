//! A bunker's scope (`programs/bunker`): the entries that limit which intents its vault runs, and
//! the mode that says whether the vault checks them. Vault-signed admin intents change the scope
//! (`change`), and the scope check applies to them as to any intent.
//!
//! An entry is one rule in readable form, such as `interface:chewing.glass/token.transfer@^1`, and
//! its key. The key hashes the rule from the values that a registry version account holds: the
//! organization's account and the SHA-256 of the name. So the bunker compares an implementation's
//! version account with the keys and reads no name. The bunker hashes each key from the name in the
//! owner's signed text, so a key and its name always agree.

mod admin;
mod change;
mod wrapper;

use alloc::string::ToString;
use core::fmt;

use bytemuck::{Pod, Zeroable};
use sdp_intents_spec::wire::DocumentIdV1;
use sdp_intents_spec::{is_id_part, Address};

pub use admin::{
    ADD_VAULT_RULE, ADMIN_ORGANIZATION, CANCEL_OWNER_PROPOSAL_RULE, CONFIGURE_RULE, NARROW_SCOPE_RULE,
    PROPOSE_OWNER_RULE, SET_CONFIG_AUTHORITY_RULE, WIDEN_SCOPE_RULE,
};
pub use change::{ScopeChangeError, ScopeNarrowing, ScopeWidening};
pub use wrapper::stated_implementation;

#[cfg(not(target_os = "solana"))]
use crate::account::BunkerAccount;
use crate::account::BUNKER_HEADER_LEN;

/// The domain of every scope key. A key hashes it, the kind, the organization's account, the
/// SHA-256 of the name, and the version rule as little-endian `u16`s.
const SCOPE_KEY_TAG: &[u8] = b"sdp-bunker/scope/v1";

pub const SCOPE_ENTRY_LEN: usize = 128;
/// The longest name that an entry holds, in bytes.
pub const SCOPE_NAME_CAPACITY: usize = 94;

/// What the bunker's slab holds after its header: a `u32` count, then the entries.
pub const BUNKER_SCOPE_LEN_OFFSET: usize = BUNKER_HEADER_LEN;
pub const BUNKER_SCOPE_ENTRIES_OFFSET: usize = BUNKER_HEADER_LEN + 4;

pub const fn default_scope_organizations(cluster: &str) -> &'static [&'static str] {
    match cluster.as_bytes() {
        b"devnet" => &[ADMIN_ORGANIZATION, "solana.org", "chewing.glass"],
        _ => &[ADMIN_ORGANIZATION, "solana.org"],
    }
}

pub const fn opened_bunker_len(cluster: &str) -> Option<usize> {
    bunker_account_len(default_scope_organizations(cluster).len())
}

/// Whether the vault checks each intent against the entries. The scope's admin intents decide how
/// the scope can change: a scope that permits neither `bunker/scope.widen` nor
/// `bunker/scope.narrow` is frozen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeMode {
    /// Every intent runs.
    Open,
    /// Only an intent that an entry permits runs.
    Scoped,
}

impl TryFrom<u8> for ScopeMode {
    type Error = ScopeError;

    fn try_from(byte: u8) -> Result<Self, ScopeError> {
        Self::ALL.into_iter().find(|mode| mode.get() == byte).ok_or(ScopeError::BadMode)
    }
}

/// The name that a scope intent's `mode` input holds.
impl core::str::FromStr for ScopeMode {
    type Err = ScopeError;

    fn from_str(name: &str) -> Result<Self, ScopeError> {
        Self::ALL.into_iter().find(|mode| mode.name() == name).ok_or(ScopeError::BadMode)
    }
}

impl ScopeMode {
    pub const ALL: [Self; 2] = [Self::Open, Self::Scoped];

    pub fn get(self) -> u8 {
        match self {
            Self::Open => 0,
            Self::Scoped => 1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Scoped => "scoped",
        }
    }

    pub fn checks_intents(self) -> bool {
        match self {
            Self::Open => false,
            Self::Scoped => true,
        }
    }

    /// Whether every intent that `other` runs also runs under `self`, with the same entries.
    pub fn permits_all_of(self, other: Self) -> bool {
        match (self, other) {
            (Self::Open, Self::Open | Self::Scoped) | (Self::Scoped, Self::Scoped) => true,
            (Self::Scoped, Self::Open) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeError {
    /// The text is not `org:`, `interface:`, `impl:` or `wrapper:` and a valid id.
    BadName,
    /// The text names a valid rule in another form, such as a version with a leading zero.
    NotCanonical,
    /// The name is longer than [`SCOPE_NAME_CAPACITY`].
    NameTooLong,
    BadMode,
}

/// A version of an implementation, such as `1.0.4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

/// The kind byte of an entry, which also starts its key's hash input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Organization,
    Interface,
    Implementation,
    Wrapper,
}

impl ScopeKind {
    pub fn get(self) -> u8 {
        match self {
            Self::Organization => 1,
            Self::Interface => 2,
            Self::Implementation => 3,
            Self::Wrapper => 4,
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
    /// `wrapper:<organization>/<name>@<major>.<minor>.<patch>`: one implementation version, which
    /// checks its stated inner intent itself. The bunker then skips its own check of that inner
    /// intent's implementation (`wrapper.rs`).
    Wrapper { organization: &'a str, name: &'a str, version: ExactVersion },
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

        if let Some(rest) = text.strip_prefix("wrapper:") {
            let ExactId { organization, name, version } = exact(rest)?;

            return Ok(Self::Wrapper { organization, name, version });
        }

        let rest = text.strip_prefix("impl:").ok_or(ScopeError::BadName)?;
        let ExactId { organization, name, version } = exact(rest)?;

        Ok(Self::Implementation { organization, name, version })
    }

    pub fn kind(&self) -> ScopeKind {
        match self {
            Self::Organization { .. } => ScopeKind::Organization,
            Self::Interface { .. } => ScopeKind::Interface,
            Self::Implementation { .. } => ScopeKind::Implementation,
            Self::Wrapper { .. } => ScopeKind::Wrapper,
        }
    }

    /// The organization, whose registry account (`["org", SHA-256 of the organization]`) the
    /// key names.
    pub fn organization(&self) -> &'a str {
        match self {
            Self::Organization { organization }
            | Self::Interface { organization, .. }
            | Self::Implementation { organization, .. }
            | Self::Wrapper { organization, .. } => organization,
        }
    }

    /// The key, with `publisher` the registry account of [`Self::organization`].
    pub fn key(&self, publisher: &Address) -> [u8; 32] {
        match self {
            Self::Organization { .. } => organization_key(publisher),
            Self::Interface { name, major, .. } => interface_key(publisher, &sha256(name.as_bytes()), *major),
            Self::Implementation { name, version, .. } => {
                implementation_key(publisher, &sha256(name.as_bytes()), *version)
            }
            Self::Wrapper { name, version, .. } => {
                exact_key(ScopeKind::Wrapper, publisher, &sha256(name.as_bytes()), *version)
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
            Self::Wrapper { organization, name, version } => {
                write!(f, "wrapper:{organization}/{name}@{}.{}.{}", version.major, version.minor, version.patch)
            }
        }
    }
}

/// The text after `impl:` or `wrapper:`.
struct ExactId<'a> {
    organization: &'a str,
    name: &'a str,
    version: ExactVersion,
}

/// `<organization>/<name>@<major>.<minor>.<patch>`. A range such as `^1` refuses.
fn exact(text: &str) -> Result<ExactId<'_>, ScopeError> {
    let (organization, rest) = text.split_once('/').ok_or(ScopeError::BadName)?;
    let (name, version) = rest.split_once('@').ok_or(ScopeError::BadName)?;
    let mut parts = version.split('.');
    let (Some(major), Some(minor), Some(patch), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(ScopeError::BadName);
    };
    let version = ExactVersion { major: number(major)?, minor: number(minor)?, patch: number(patch)? };

    Ok(ExactId { organization: id_part(organization)?, name: id_part(name)?, version })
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

/// The SHA-256 of an organization's name, the seed of its registry account after `"org"`.
pub fn organization_name_hash(organization: &str) -> [u8; 32] {
    sha256(organization.as_bytes())
}

pub fn organization_key(publisher: &Address) -> [u8; 32] {
    hash(&[SCOPE_KEY_TAG, &[ScopeKind::Organization.get()], &publisher.0])
}

pub fn interface_key(publisher: &Address, name_hash: &[u8; 32], major: u16) -> [u8; 32] {
    hash(&[SCOPE_KEY_TAG, &[ScopeKind::Interface.get()], &publisher.0, name_hash, &major.to_le_bytes()])
}

pub fn implementation_key(publisher: &Address, name_hash: &[u8; 32], version: ExactVersion) -> [u8; 32] {
    exact_key(ScopeKind::Implementation, publisher, name_hash, version)
}

/// The key of the `wrapper:` rule of the implementation `id`.
pub fn wrapper_key(id: &DocumentIdV1) -> [u8; 32] {
    exact_key(ScopeKind::Wrapper, &id.publisher, &id.name_hash, exact_version(id))
}

fn exact_key(kind: ScopeKind, publisher: &Address, name_hash: &[u8; 32], version: ExactVersion) -> [u8; 32] {
    let ExactVersion { major, minor, patch } = version;

    hash(&[
        SCOPE_KEY_TAG,
        &[kind.get()],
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
/// that major version, itself, and itself as a wrapper. `implementation` and `implements` come from
/// the implementation's registry version account.
pub fn candidate_keys(implementation: &DocumentIdV1, implements: &DocumentIdV1) -> [[u8; 32]; 4] {
    [
        organization_key(&implementation.publisher),
        interface_key(&implements.publisher, &implements.name_hash, implements.version.major.get()),
        implementation_key(&implementation.publisher, &implementation.name_hash, exact_version(implementation)),
        wrapper_key(implementation),
    ]
}

/// Whether an entry of `entries`, sorted by key, holds one of `candidates`.
pub fn permits(entries: &[ScopeEntry], candidates: &[[u8; 32]]) -> bool {
    candidates.iter().any(|candidate| entries.binary_search_by(|entry| entry.key.cmp(candidate)).is_ok())
}

/// One entry of the bunker's slab: the kind, the key, and the rule's name.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct ScopeEntry {
    pub kind: u8,
    pub key: [u8; 32],
    pub name_len: u8,
    /// The name's UTF-8 bytes, then zeros.
    pub name: [u8; SCOPE_NAME_CAPACITY],
}

const _: () = {
    assert!(core::mem::size_of::<ScopeEntry>() == SCOPE_ENTRY_LEN);
    assert!(core::mem::align_of::<ScopeEntry>() == 1);
    assert!(core::mem::offset_of!(ScopeEntry, kind) == 0);
    assert!(core::mem::offset_of!(ScopeEntry, key) == 1);
    assert!(core::mem::offset_of!(ScopeEntry, name_len) == 33);
    assert!(core::mem::offset_of!(ScopeEntry, name) == 34);
    assert!(SCOPE_NAME_CAPACITY < 256);
};

impl ScopeEntry {
    /// The entry of `rule`, with `publisher` the registry account of its organization.
    pub fn new(rule: &ScopeRule<'_>, publisher: &Address) -> Result<Self, ScopeError> {
        let text = rule.to_string();
        let bytes = text.as_bytes();
        let name_len = u8::try_from(bytes.len()).map_err(|_| ScopeError::NameTooLong)?;
        let mut name = [0; SCOPE_NAME_CAPACITY];
        name.get_mut(..bytes.len()).ok_or(ScopeError::NameTooLong)?.copy_from_slice(bytes);

        Ok(Self { kind: rule.kind().get(), key: rule.key(publisher), name_len, name })
    }

    #[cfg(not(target_os = "solana"))]
    pub fn name(&self) -> Option<&str> {
        core::str::from_utf8(self.name.get(..usize::from(self.name_len))?).ok()
    }
}

/// The scope that a bunker's account holds, read from its data.
#[cfg(not(target_os = "solana"))]
pub struct StoredScope<'a> {
    pub mode: ScopeMode,
    pub entries: &'a [ScopeEntry],
}

#[cfg(not(target_os = "solana"))]
impl<'a> StoredScope<'a> {
    /// The scope of a bunker's account data, or `None` for data that [`BunkerAccount::parse`]
    /// refuses.
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        BunkerAccount::parse(data).ok().map(|account| account.scope())
    }
}

/// The size of a bunker's account that holds `entries` entries, with its discriminator.
pub const fn bunker_account_len(entries: usize) -> Option<usize> {
    let Some(entries_len) = entries.checked_mul(SCOPE_ENTRY_LEN) else { return None };

    entries_len.checked_add(8 + BUNKER_SCOPE_ENTRIES_OFFSET)
}

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    solana_sha256_hasher::hashv(parts).to_bytes()
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    solana_sha256_hasher::hash(bytes).to_bytes()
}

#[cfg(test)]
mod tests;
