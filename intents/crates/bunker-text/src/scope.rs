//! A bunker's scope (`programs/bunker`): the entries that limit which intents its vault runs, the
//! mode that limits how the entries change, and the text that changes them.
//!
//! An entry is one rule in readable form, such as `interface:chewing.glass/token.transfer@^1`, and
//! its key. The key hashes the rule from the values that a registry version account holds: the
//! organization's account and the SHA-256 of the name. So the bunker compares an implementation's
//! version account with the keys and reads no name. The bunker hashes each key from the name in the
//! owner's signed text, so a key and its name always agree.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use bytemuck::{Pod, Zeroable};
use sdp_intents_render::{base58, network_name, with_decimals};
use sdp_intents_spec::wire::DocumentIdV1;
use sdp_intents_spec::{is_id_part, Address};

use crate::nonce::{EpochNonce, BUNKER_HEADER_LEN};
use crate::policy::MessageWindow;

/// The domain of every scope key. A key hashes it, the kind, the organization's account, the
/// SHA-256 of the name, and the version rule as little-endian `u16`s.
const SCOPE_KEY_TAG: &[u8] = b"sdp-bunker/scope/v1";

pub const SCOPE_ENTRY_LEN: usize = 128;
/// The longest name that an entry holds, in bytes.
pub const SCOPE_NAME_CAPACITY: usize = 94;

/// What the bunker's slab holds after its header: a `u32` count, then the entries.
pub const BUNKER_SCOPE_LEN_OFFSET: usize = BUNKER_HEADER_LEN;
pub const BUNKER_SCOPE_ENTRIES_OFFSET: usize = BUNKER_HEADER_LEN + 4;

/// How the owner can change the scope. A mode only moves to a later one in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScopeMode {
    /// Every intent runs, and the owner can change the entries.
    Open,
    /// Only an intent that an entry permits runs. The owner can add and remove entries.
    Scoped,
    /// As `Scoped`, but the owner can only remove entries.
    NarrowOnly,
    /// As `Scoped`, and nothing changes the scope again.
    Frozen,
}

impl TryFrom<u8> for ScopeMode {
    type Error = ScopeError;

    fn try_from(byte: u8) -> Result<Self, ScopeError> {
        Self::ALL.into_iter().find(|mode| mode.get() == byte).ok_or(ScopeError::BadMode)
    }
}

impl ScopeMode {
    pub const ALL: [Self; 4] = [Self::Open, Self::Scoped, Self::NarrowOnly, Self::Frozen];

    pub fn get(self) -> u8 {
        match self {
            Self::Open => 0,
            Self::Scoped => 1,
            Self::NarrowOnly => 2,
            Self::Frozen => 3,
        }
    }

    /// Whether the vault checks each intent against the entries.
    pub fn checks_intents(self) -> bool {
        match self {
            Self::Open => false,
            Self::Scoped | Self::NarrowOnly | Self::Frozen => true,
        }
    }

    /// Whether a text can change the scope to `next`. A frozen scope never changes.
    pub fn may_become(self, next: Self) -> bool {
        match self {
            Self::Frozen => false,
            Self::Open | Self::Scoped | Self::NarrowOnly => next >= self,
        }
    }

    pub fn may_add(self) -> bool {
        match self {
            Self::Open | Self::Scoped => true,
            Self::NarrowOnly | Self::Frozen => false,
        }
    }

    pub fn may_remove(self) -> bool {
        match self {
            Self::Open | Self::Scoped | Self::NarrowOnly => true,
            Self::Frozen => false,
        }
    }

    fn line(self) -> &'static str {
        match self {
            Self::Open => "mode: open. Every intent runs.",
            Self::Scoped => "mode: scoped. Only the intents in the scope run. The vault cannot return to open.",
            Self::NarrowOnly => "mode: narrow only. Only the intents in the scope run. Entries can only be removed.",
            Self::Frozen => "mode: frozen. Only the intents in the scope run. The scope can never change again.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeError {
    /// The text is not `org:`, `interface:` or `impl:` and a valid id.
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

            return Ok(Self::Interface { organization: id_part(organization)?, name: id_part(name)?, major: number(major)? });
        }

        let rest = text.strip_prefix("impl:").ok_or(ScopeError::BadName)?;
        let (organization, rest) = rest.split_once('/').ok_or(ScopeError::BadName)?;
        let (name, version) = rest.split_once('@').ok_or(ScopeError::BadName)?;
        let mut parts = version.split('.');
        let (Some(major), Some(minor), Some(patch), None) = (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(ScopeError::BadName);
        };
        let version = ExactVersion { major: number(major)?, minor: number(minor)?, patch: number(patch)? };

        Ok(Self::Implementation { organization: id_part(organization)?, name: id_part(name)?, version })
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
    pub fn key(&self, publisher: &Address) -> [u8; 32] {
        match self {
            Self::Organization { .. } => organization_key(publisher),
            Self::Interface { name, major, .. } => interface_key(publisher, &sha256(name.as_bytes()), *major),
            Self::Implementation { name, version, .. } => {
                implementation_key(publisher, &sha256(name.as_bytes()), *version)
            }
        }
    }
}

impl fmt::Display for ScopeRule<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Organization { organization } => write!(f, "org:{organization}"),
            Self::Interface { organization, name, major } => write!(f, "interface:{organization}/{name}@^{major}"),
            Self::Implementation { organization, name, version } => write!(
                f,
                "impl:{organization}/{name}@{}.{}.{}",
                version.major, version.minor, version.patch
            ),
        }
    }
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
    let ExactVersion { major, minor, patch } = version;

    hash(&[
        SCOPE_KEY_TAG,
        &[ScopeKind::Implementation.get()],
        &publisher.0,
        name_hash,
        &major.to_le_bytes(),
        &minor.to_le_bytes(),
        &patch.to_le_bytes(),
    ])
}

/// The keys that permit an implementation: its organization, the interface that it implements at
/// that major version, and itself. `implementation` and `implements` come from the implementation's
/// registry version account.
pub fn candidate_keys(implementation: &DocumentIdV1, implements: &DocumentIdV1) -> [[u8; 32]; 3] {
    let exact = ExactVersion {
        major: implementation.version.major.get(),
        minor: implementation.version.minor.get(),
        patch: implementation.version.patch.get(),
    };

    [
        organization_key(&implementation.publisher),
        interface_key(&implements.publisher, &implements.name_hash, implements.version.major.get()),
        implementation_key(&implementation.publisher, &implementation.name_hash, exact),
    ]
}

/// Whether an entry of `entries`, sorted by key, holds one of `candidates`.
pub fn permits(entries: &[ScopeEntry], candidates: &[[u8; 32]; 3]) -> bool {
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

    pub fn name(&self) -> Option<&str> {
        core::str::from_utf8(self.name.get(..usize::from(self.name_len))?).ok()
    }
}

/// The scope that a bunker's account holds, read from its data.
pub struct StoredScope<'a> {
    pub mode: ScopeMode,
    pub entries: &'a [ScopeEntry],
}

impl<'a> StoredScope<'a> {
    /// `data` holds the 8-byte discriminator, the header, the count and the entries.
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        let header = data.get(8..)?;
        let mode = ScopeMode::try_from(*header.get(crate::nonce::BUNKER_SCOPE_MODE_OFFSET)?).ok()?;
        let count = header.get(BUNKER_SCOPE_LEN_OFFSET..)?.first_chunk::<4>()?;
        let count = usize::try_from(u32::from_le_bytes(*count)).ok()?;
        let end = count.checked_mul(SCOPE_ENTRY_LEN)?.checked_add(BUNKER_SCOPE_ENTRIES_OFFSET)?;
        let entries = bytemuck::try_cast_slice(header.get(BUNKER_SCOPE_ENTRIES_OFFSET..end)?).ok()?;

        Some(Self { mode, entries })
    }
}

/// The size of a bunker's account that holds `entries` entries, with its discriminator.
pub fn bunker_account_len(entries: usize) -> Option<usize> {
    entries.checked_mul(SCOPE_ENTRY_LEN)?.checked_add(8 + BUNKER_SCOPE_ENTRIES_OFFSET)
}

/// What a scope text changes. The bunker applies the removals first, then the additions, then the
/// mode.
pub struct ScopeEdit<'a> {
    pub add: &'a [ScopeRule<'a>],
    pub remove: &'a [ScopeRule<'a>],
    pub mode: ScopeMode,
}

/// The rent that a scope text moves between the vault and the bunker's account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeRent {
    Unchanged,
    /// The vault pays at most this many lamports.
    Charge(u64),
    /// The vault gets back at least this many lamports.
    Refund(u64),
}

impl ScopeRent {
    /// The change between the rent-exempt balances before and after.
    pub fn between(before: u64, after: u64) -> Self {
        match after.cmp(&before) {
            core::cmp::Ordering::Equal => Self::Unchanged,
            core::cmp::Ordering::Greater => Self::Charge(after.abs_diff(before)),
            core::cmp::Ordering::Less => Self::Refund(after.abs_diff(before)),
        }
    }

    fn line(self) -> Option<String> {
        let sol = |lamports: u64| with_decimals(lamports.to_string(), Some(9));

        match self {
            Self::Unchanged => None,
            Self::Charge(lamports) => Some(format!("Rent: up to {} SOL from your vault", sol(lamports))),
            Self::Refund(lamports) => Some(format!("Rent: at least {} SOL back to your vault", sol(lamports))),
        }
    }
}

/// The text of a scope change. `entries` is the count after the change. Like a settings change,
/// it moves the epoch, so it cancels every text that has not run.
pub fn bunker_scope_text(
    cluster: &str,
    vault: &Address,
    edit: &ScopeEdit<'_>,
    entries: usize,
    rent: ScopeRent,
    nonce: &EpochNonce,
    window: MessageWindow,
) -> String {
    let count = match (entries, edit.mode.checks_intents()) {
        (0, true) => "The scope then has no entries, so the vault runs no intent.".to_owned(),
        (1, _) => "The scope then has 1 entry.".to_owned(),
        (count, _) => format!("The scope then has {count} entries."),
    };
    let lines = [format!("change the scope of vault {} and cancel every unexecuted text", base58(vault))]
        .into_iter()
        .chain(edit.remove.iter().map(|rule| format!("remove: {rule}")))
        .chain(edit.add.iter().map(|rule| format!("add: {rule}")))
        .chain([edit.mode.line().to_owned(), count])
        .chain(rent.line())
        .collect::<Vec<_>>();

    format!(
        "{}\n\nNetwork: {}\nNonce: {}\n{}",
        lines.join("\n"),
        network_name(cluster),
        nonce.text(),
        window.text()
    )
}

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    solana_sha256_hasher::hashv(parts).to_bytes()
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    solana_sha256_hasher::hash(bytes).to_bytes()
}

#[cfg(test)]
mod tests;
