//! Views of the registry's accounts, read in place. Each struct repeats the layout of the
//! registry's own `#[account]` struct, because the WebAssembly verifier cannot build Anchor. The
//! `const` assertions below hold the sizes and offsets that the registry also asserts.

use bytemuck::{Pod, Zeroable};

use intents_spec::builder::pin::{BuilderPin, BuilderPinV1};
use intents_spec::wire::{DocumentKind, PodBool, PodU32, PodU64, SemverV1};
use intents_spec::Address;

use crate::RegistryError;

pub const VERSION_DOCUMENT_OFFSET: usize = intents_spec::VERSION_HEADER_LEN;
const DISCRIMINATOR_LEN: usize = 8;

/// The Anchor discriminator of each account: the first 8 bytes of `sha256("account:<name>")`.
pub const CONFIG_DISCRIMINATOR: [u8; 8] = [54, 17, 171, 183, 128, 65, 162, 34];
pub const ORGANIZATION_DISCRIMINATOR: [u8; 8] = [179, 162, 27, 240, 122, 53, 153, 129];
pub const INDEX_DISCRIMINATOR: [u8; 8] = [177, 63, 132, 129, 187, 8, 159, 245];
pub const INTERFACE_DISCRIMINATOR: [u8; 8] = [57, 128, 27, 73, 123, 154, 34, 182];
pub const IMPLEMENTATION_DISCRIMINATOR: [u8; 8] = [65, 167, 68, 231, 67, 72, 161, 41];
pub const CIRCUIT_DISCRIMINATOR: [u8; 8] = [252, 216, 191, 73, 36, 199, 146, 222];

const MAX_ORGANIZATION_NAME: usize = 64;
/// The `u32` byte length of the lists stands before them.
const INDEX_LISTS_OFFSET: usize = DISCRIMINATOR_LEN + size_of::<VersionIndexV1>() + size_of::<PodU32>();

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RegistryConfigV1 {
    admin: Address,
    organizations_gated: PodBool,
    pause_authority: Address,
    pause_admin: Address,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OrganizationV1 {
    authority: Address,
    name_hash: [u8; 32],
    name: [u8; MAX_ORGANIZATION_NAME],
    name_len: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VersionIndexV1 {
    kind: u8,
    organization: Address,
    name_hash: [u8; 32],
    update_authority: Address,
    approve_authority: Address,
    interface: Address,
    approve_new_versions: PodBool,
    has_head: PodBool,
    head: SemverV1,
    version_count: PodU32,
    deprecated: PodBool,
    replaced_by: Address,
    end_of_life: PodU64,
    paused: PodBool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VersionEntryV1 {
    version: SemverV1,
    publish_slot: PodU64,
    approved: PodBool,
    removed: PodBool,
    tier: u8,
    released_slot: PodU64,
}

/// The registry's config: its admin, whether only the admin creates organizations, and the definition
/// pause authority and pause admin.
pub struct ConfigView<'a> {
    fixed: &'a RegistryConfigV1,
}

impl<'a> ConfigView<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, RegistryError> {
        Ok(Self { fixed: fixed(data, &CONFIG_DISCRIMINATOR)? })
    }

    pub fn admin(&self) -> &'a Address {
        &self.fixed.admin
    }

    pub fn organizations_gated(&self) -> bool {
        self.fixed.organizations_gated.get()
    }

    /// The key that pauses and unpauses any interface or implementation.
    pub fn pause_authority(&self) -> &'a Address {
        &self.fixed.pause_authority
    }

    pub fn pause_admin(&self) -> &'a Address {
        &self.fixed.pause_admin
    }
}

pub struct OrganizationView<'a> {
    fixed: &'a OrganizationV1,
}

impl<'a> OrganizationView<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, RegistryError> {
        Ok(Self { fixed: fixed(data, &ORGANIZATION_DISCRIMINATOR)? })
    }

    pub fn authority(&self) -> &'a Address {
        &self.fixed.authority
    }

    pub fn name(&self) -> Result<&'a str, RegistryError> {
        let name = self.fixed.name.get(..usize::from(self.fixed.name_len)).ok_or(RegistryError::WrongAccount)?;

        core::str::from_utf8(name).map_err(|_| RegistryError::WrongAccount)
    }
}

/// The data of the organization account of `name`, as the registry writes it, with a zero authority.
/// A test that holds a registry account at hand builds it here, so it follows the layout.
pub fn organization_data(name: &str) -> Option<Vec<u8>> {
    let name_len = u8::try_from(name.len()).ok()?;
    let mut fixed = OrganizationV1 { name_hash: crate::name_hash(name), name_len, ..OrganizationV1::zeroed() };
    fixed.name.get_mut(..name.len())?.copy_from_slice(name.as_bytes());

    Some([&ORGANIZATION_DISCRIMINATOR[..], bytemuck::bytes_of(&fixed)].concat())
}

const _: () = {
    assert!(size_of::<RegistryConfigV1>() == 97);
    assert!(align_of::<RegistryConfigV1>() == 1);
    assert!(core::mem::offset_of!(RegistryConfigV1, organizations_gated) == 32);
    assert!(core::mem::offset_of!(RegistryConfigV1, pause_authority) == 33);
    assert!(core::mem::offset_of!(RegistryConfigV1, pause_admin) == 65);
    assert!(size_of::<OrganizationV1>() == 129);
    assert!(core::mem::offset_of!(OrganizationV1, name_len) == 128);
    assert!(size_of::<VersionIndexV1>() == 215);
    assert!(core::mem::offset_of!(VersionIndexV1, head) == 163);
    assert!(core::mem::offset_of!(VersionIndexV1, version_count) == 169);
    assert!(core::mem::offset_of!(VersionIndexV1, paused) == 214);
    assert!(size_of::<VersionEntryV1>() == 25);
    assert!(core::mem::offset_of!(VersionEntryV1, tier) == 16);
    assert!(core::mem::offset_of!(VersionEntryV1, released_slot) == 17);
};

/// An index: the fixed part, the entries in version order, the approvals, and any builder pins.
pub struct IndexView<'a> {
    fixed: &'a VersionIndexV1,
    versions: &'a [VersionEntryV1],
    approved: &'a [Address],
    pins: &'a [BuilderPinV1],
}

/// What an index holds about one version.
/// A publisher's notice that a document has a replacement, or an end of life, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deprecation {
    pub replaced_by: Option<Address>,
    /// Unix seconds.
    pub end_of_life: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionEntry {
    pub version: SemverV1,
    pub publish_slot: u64,
    pub approved: bool,
    pub removed: bool,
    pub tier: u8,
    /// The slot from which the version's age counts: its publish, its approval, or the head move
    /// that released it, whichever came last.
    pub released_slot: u64,
}

impl From<&VersionEntryV1> for VersionEntry {
    fn from(entry: &VersionEntryV1) -> Self {
        Self {
            version: entry.version,
            publish_slot: entry.publish_slot.get(),
            approved: entry.approved.get(),
            removed: entry.removed.get(),
            tier: entry.tier,
            released_slot: entry.released_slot.get(),
        }
    }
}

impl<'a> IndexView<'a> {
    /// Only an implementation holds pins after its versions. Any other kind holds approvals there.
    pub fn parse(data: &'a [u8]) -> Result<Self, RegistryError> {
        let fixed: &VersionIndexV1 = fixed(data, &INDEX_DISCRIMINATOR)?;
        let lists = data.get(INDEX_LISTS_OFFSET..).ok_or(RegistryError::WrongAccount)?;
        let versions_len = usize::try_from(fixed.version_count.get())
            .ok()
            .and_then(|count| count.checked_mul(size_of::<VersionEntryV1>()))
            .ok_or(RegistryError::WrongAccount)?;
        let (versions, rest) = lists.split_at_checked(versions_len).ok_or(RegistryError::WrongAccount)?;
        let (approved, pins): (&[u8], &[u8]) = match fixed.kind == u8::from(DocumentKind::Implementation) {
            true => (&[], rest),
            false => (rest, &[]),
        };

        Ok(Self {
            fixed,
            versions: bytemuck::try_cast_slice(versions).map_err(|_| RegistryError::WrongAccount)?,
            approved: bytemuck::try_cast_slice(approved).map_err(|_| RegistryError::WrongAccount)?,
            pins: BuilderPinV1::parse_slice(pins).ok_or(RegistryError::WrongAccount)?,
        })
    }

    pub fn builder_pin(&self, version: &SemverV1) -> Option<BuilderPin> {
        self.pins.iter().find(|pin| pin.version() == version).map(BuilderPinV1::pin)
    }

    pub fn has_builder_pins(&self) -> bool {
        !self.pins.is_empty()
    }

    pub fn kind(&self) -> Result<DocumentKind, RegistryError> {
        DocumentKind::try_from(self.fixed.kind).map_err(|_| RegistryError::WrongAccount)
    }

    pub fn organization(&self) -> &'a Address {
        &self.fixed.organization
    }

    pub fn name_hash(&self) -> &'a [u8; 32] {
        &self.fixed.name_hash
    }

    /// The interface's index, on an implementation index.
    pub fn interface(&self) -> &'a Address {
        &self.fixed.interface
    }

    /// Each version, oldest first.
    pub fn versions(&self) -> impl Iterator<Item = VersionEntry> + 'a {
        self.versions.iter().map(VersionEntry::from)
    }

    /// The index address of each implementation that an interface approves.
    pub fn approved(&self) -> &'a [Address] {
        self.approved
    }

    pub fn update_authority(&self) -> &'a Address {
        &self.fixed.update_authority
    }

    pub fn approve_authority(&self) -> &'a Address {
        &self.fixed.approve_authority
    }

    /// The replacement's index and the end of life, when the publisher deprecated the document.
    pub fn deprecation(&self) -> Option<Deprecation> {
        self.fixed.deprecated.get().then(|| Deprecation {
            replaced_by: (self.fixed.replaced_by != Address::default()).then_some(self.fixed.replaced_by),
            end_of_life: (self.fixed.end_of_life.get() != 0).then(|| self.fixed.end_of_life.get()),
        })
    }

    /// Whether a definition pause role paused the document, so that no intent of it begins.
    pub fn paused(&self) -> bool {
        self.fixed.paused.get()
    }

    pub fn head(&self) -> Option<SemverV1> {
        self.fixed.has_head.get().then_some(self.fixed.head)
    }

    pub fn approve_new_versions(&self) -> bool {
        self.fixed.approve_new_versions.get()
    }

    pub fn approves(&self, implementation_index: &Address) -> bool {
        self.approved.contains(implementation_index)
    }

    pub fn entry(&self, version: &SemverV1) -> Option<VersionEntry> {
        self.versions.iter().find(|entry| entry.version == *version).map(VersionEntry::from)
    }
}

/// The fixed part after the discriminator.
fn fixed<'a, T: Pod>(data: &'a [u8], discriminator: &[u8; 8]) -> Result<&'a T, RegistryError> {
    if !data.starts_with(discriminator) {
        return Err(RegistryError::WrongAccount);
    }

    intents_spec::account_fixed(data).ok_or(RegistryError::WrongAccount)
}

#[cfg(test)]
mod tests {
    use sha2::{Digest as _, Sha256};

    use super::*;

    #[test]
    fn each_discriminator_is_the_one_that_anchor_derives_from_the_account_name() {
        let pins = [
            ("RegistryConfigV1", CONFIG_DISCRIMINATOR),
            ("OrganizationV1", ORGANIZATION_DISCRIMINATOR),
            ("VersionIndexV1", INDEX_DISCRIMINATOR),
            ("InterfaceV1", INTERFACE_DISCRIMINATOR),
            ("ImplementationV1", IMPLEMENTATION_DISCRIMINATOR),
            ("CircuitV1", CIRCUIT_DISCRIMINATOR),
        ];

        for (name, discriminator) in pins {
            let digest = Sha256::digest(format!("account:{name}").as_bytes());

            assert_eq!(digest.get(..8), Some(&discriminator[..]), "{name}");
        }
    }
}
