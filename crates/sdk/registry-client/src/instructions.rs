//! The registry's instructions in Anchor v2's layout: the first 8 bytes of the SHA-256 of
//! `global:<instruction>`, then each argument in borsh, with each account at the place and in the role
//! that the registry's account struct gives it.

use sha2::{Digest as _, Sha256};

use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::{AccountRole, Address};

use crate::{
    config_address, organization_address, program_data_address, Meta, RegistryError, RegistryInstruction,
    REGISTRY_PROGRAM,
};

pub(crate) use intents_engine::payers::SYSTEM_PROGRAM;
/// A registry buffer holds a document of at most 10,000 bytes.
const MAX_DOCUMENT_LEN: usize = 10_000;

/// Creates the config with organizations gated and both pause roles set.
/// The program's upgrade authority signs.
pub fn initialize_config(
    payer: &Address,
    upgrade_authority: &Address,
    admin: &Address,
    pause_authority: &Address,
    pause_admin: &Address,
) -> Result<RegistryInstruction, RegistryError> {
    let accounts = vec![
        writable_signer(payer),
        signer(upgrade_authority),
        readonly(&program_data_address()?),
        writable(&config_address()?),
        readonly(&SYSTEM_PROGRAM),
    ];

    Ok(instruction("initialize_config", &[&admin.0, &pause_authority.0, &pause_admin.0], accounts))
}

/// A change to the config. Each field that is set replaces the config's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConfigChange {
    pub admin: Option<Address>,
    pub organizations_gated: Option<bool>,
}

/// Moves the registry admin, or gates organization creation to the admin, or opens it to anyone.
/// The admin signs.
pub fn set_config(admin: &Address, change: ConfigChange) -> Result<RegistryInstruction, RegistryError> {
    let new_admin = borsh_option(change.admin.map(|address| address.0.to_vec()));
    let gated = borsh_option(change.organizations_gated.map(|gated| vec![u8::from(gated)]));

    Ok(instruction("set_config", &[&new_admin, &gated], vec![writable(&config_address()?), signer(admin)]))
}

/// A borsh `Option`: a tag byte, then the value when there is one.
fn borsh_option(value: Option<Vec<u8>>) -> Vec<u8> {
    match value {
        Some(bytes) => [&[1][..], &bytes].concat(),
        None => vec![0],
    }
}

/// Creates the organization `name` with `authority`. While the registry gates organizations, the
/// creator must be its admin.
pub fn create_organization(
    payer: &Address,
    creator: &Address,
    name: &str,
    authority: &Address,
) -> Result<RegistryInstruction, RegistryError> {
    let accounts = vec![
        writable_signer(payer),
        signer(creator),
        readonly(&config_address()?),
        writable(&organization_address(name)?),
        readonly(&SYSTEM_PROGRAM),
    ];

    Ok(instruction(
        "create_organization",
        &[&crate::name_hash(name), &borsh_bytes(name.as_bytes()).ok_or(RegistryError::DocumentTooLarge)?, &authority.0],
        accounts,
    ))
}

/// Moves the organization's authority to `new_authority`. Its current authority signs.
pub fn set_organization_authority(
    organization: &Address,
    authority: &Address,
    new_authority: &Address,
) -> RegistryInstruction {
    instruction("set_organization_authority", &[&new_authority.0], vec![writable(organization), signer(authority)])
}

/// Writes `bytes` at `offset` of the buffer `buffer_id` of `writer`, which holds a document of
/// `document_len` bytes.
pub fn write_buffer(
    writer: &Address,
    buffer: &Address,
    buffer_id: u32,
    document_len: usize,
    offset: usize,
    bytes: &[u8],
) -> Result<RegistryInstruction, RegistryError> {
    if document_len > MAX_DOCUMENT_LEN {
        return Err(RegistryError::DocumentTooLarge);
    }

    let to_u16 = |value: usize| u16::try_from(value).map_err(|_| RegistryError::DocumentTooLarge);
    let accounts = vec![writable_signer(writer), writable(buffer), readonly(&SYSTEM_PROGRAM)];
    let args: [&[u8]; 4] = [
        &buffer_id.to_le_bytes(),
        &to_u16(document_len)?.to_le_bytes(),
        &to_u16(offset)?.to_le_bytes(),
        &borsh_bytes(bytes).ok_or(RegistryError::DocumentTooLarge)?,
    ];

    Ok(instruction("write_buffer", &args, accounts))
}

/// The signer, the organization that resolves its authority, and the index that changes.
pub struct IndexChange {
    pub authority: Address,
    pub organization: Address,
    pub index: Address,
}

/// The tag of each variant of the registry's `IndexUpdate` and `ApprovalUpdate`, in their order.
const SET_HEAD: u8 = 0;
const SET_UPDATE_AUTHORITY: u8 = 1;
const SET_DEPRECATION: u8 = 2;
const SET_APPROVE_AUTHORITY: u8 = 0;
const SET_APPROVAL_POLICY: u8 = 1;

impl IndexChange {
    pub fn set_approval_policy(&self, approve_new_versions: bool) -> RegistryInstruction {
        let args: [&[u8]; 2] = [&[SET_APPROVAL_POLICY], &[u8::from(approve_new_versions)]];

        instruction("update_approvals", &args, self.accounts())
    }

    pub fn set_approve_authority(&self, new_authority: &Address) -> RegistryInstruction {
        instruction("update_approvals", &[&[SET_APPROVE_AUTHORITY], &new_authority.0], self.accounts())
    }

    pub fn set_update_authority(&self, new_authority: &Address) -> RegistryInstruction {
        self.update_index(&[&[SET_UPDATE_AUTHORITY], &new_authority.0], None)
    }

    pub fn set_head(&self, version: &SemverV1) -> RegistryInstruction {
        self.update_index(&[&[SET_HEAD], &version.major.0, &version.minor.0, &version.patch.0], None)
    }

    /// `None` clears the mark. `end_of_life` is Unix seconds, or zero for none.
    pub fn set_deprecation(&self, deprecation: Option<&crate::Deprecation>) -> RegistryInstruction {
        let replacement = deprecation.and_then(|deprecation| deprecation.replaced_by);
        let end_of_life = deprecation.and_then(|deprecation| deprecation.end_of_life).unwrap_or(0);
        let args: [&[u8]; 3] = [&[SET_DEPRECATION], &[u8::from(deprecation.is_some())], &end_of_life.to_le_bytes()];

        self.update_index(&args, replacement)
    }

    /// Removes the live `version`, whose account is `version_account`, and pays its rent to
    /// `recipient`.
    pub fn remove(&self, version: &SemverV1, version_account: &Address, recipient: &Address) -> RegistryInstruction {
        let accounts = [self.accounts(), vec![writable(version_account), writable(recipient)]].concat();

        instruction("remove", &[&version.major.0, &version.minor.0, &version.patch.0], accounts)
    }

    /// Anchor names an absent optional account by the program's own address.
    fn update_index(&self, args: &[&[u8]], replacement: Option<Address>) -> RegistryInstruction {
        let replacement = readonly(&replacement.unwrap_or(REGISTRY_PROGRAM));

        instruction("update_index", args, [self.accounts(), vec![replacement]].concat())
    }

    fn accounts(&self) -> Vec<Meta> {
        vec![signer(&self.authority), readonly(&self.organization), writable(&self.index)]
    }
}

/// The accounts of `publish`. `interface_index` and `interface_version` are set when `index` is an
/// implementation's: the interface's index, and the version that the implementation implements.
pub struct Publication {
    pub payer: Address,
    pub authority: Address,
    pub organization: Address,
    pub index: Address,
    pub buffer: Address,
    pub buffer_writer: Address,
    pub version: Address,
    pub interface_index: Option<Address>,
    pub interface_version: Option<Address>,
    /// For an interface, the version accounts of its live versions beside the new one in its
    /// major, which `publish` checks the new version against.
    pub lower_version: Option<Address>,
    pub higher_version: Option<Address>,
}

impl Publication {
    /// `publish` creates the version account from the buffer, which must hash to `document_hash` and
    /// hold the document of `kind`, `name_hash` and `version`. Anchor names an absent optional
    /// account by the program's own address.
    pub fn instruction(
        &self,
        document_hash: &[u8; 32],
        kind: DocumentKind,
        name_hash: &[u8; 32],
        version: &SemverV1,
    ) -> Result<RegistryInstruction, RegistryError> {
        let kind = match kind {
            DocumentKind::Interface => 0u8,
            DocumentKind::Implementation => 1,
            DocumentKind::Circuit => 2,
            DocumentKind::Intent | DocumentKind::GuardConfig | DocumentKind::GuardCounter => {
                return Err(RegistryError::NotPublishable)
            }
        };
        let accounts = vec![
            writable_signer(&self.payer),
            signer(&self.authority),
            readonly(&self.organization),
            writable(&self.index),
            writable(&self.buffer),
            writable(&self.buffer_writer),
            writable(&self.version),
            readonly(&self.interface_index.unwrap_or(REGISTRY_PROGRAM)),
            readonly(&self.interface_version.unwrap_or(REGISTRY_PROGRAM)),
            readonly(&SYSTEM_PROGRAM),
            readonly(&self.lower_version.unwrap_or(REGISTRY_PROGRAM)),
            readonly(&self.higher_version.unwrap_or(REGISTRY_PROGRAM)),
        ];

        let args = [&document_hash[..], &[kind], name_hash, &version.major.0, &version.minor.0, &version.patch.0];

        Ok(instruction("publish", &args, accounts))
    }
}

/// An approval by the interface's approve authority. `organization` is the interface's.
pub struct Approval {
    pub authority: Address,
    pub organization: Address,
    pub interface_index: Address,
    pub implementation_index: Address,
}

impl Approval {
    /// Approves `version`, and adds the implementation to the interface's list when it is missing.
    /// A listing clears the approvals of the implementation's other versions.
    pub fn approve(&self, payer: &Address, version: &SemverV1) -> RegistryInstruction {
        let accounts = vec![
            writable_signer(payer),
            signer(&self.authority),
            readonly(&self.organization),
            writable(&self.interface_index),
            writable(&self.implementation_index),
            readonly(&SYSTEM_PROGRAM),
        ];

        instruction("approve", &[&version.major.0, &version.minor.0, &version.patch.0], accounts)
    }

    /// Takes the implementation off the interface's list. Freed rent goes to `recipient`.
    pub fn unlist(&self, recipient: &Address) -> RegistryInstruction {
        let accounts = vec![
            signer(&self.authority),
            readonly(&self.organization),
            writable(&self.interface_index),
            readonly(&self.implementation_index),
            writable(recipient),
        ];

        instruction("unlist", &[], accounts)
    }

    /// Withdraws the approval of `version`.
    pub fn unapprove_version(&self, version: &SemverV1) -> RegistryInstruction {
        let accounts = vec![
            signer(&self.authority),
            readonly(&self.organization),
            readonly(&self.interface_index),
            writable(&self.implementation_index),
        ];

        instruction("unapprove_version", &[&version.major.0, &version.minor.0, &version.patch.0], accounts)
    }

    /// Pins a published version to a loader-v3 program at the reviewed deployment slot.
    /// The version can receive one pin.
    pub fn set_builder_pin(
        &self,
        payer: &Address,
        version: &SemverV1,
        implementation_version: &Address,
        pin: intents_spec::builder::pin::BuilderPin,
    ) -> Result<RegistryInstruction, crate::RegistryError> {
        let program_data = crate::builder_program_data_address(&pin.program)?;
        let accounts = vec![
            writable_signer(payer),
            signer(&self.authority),
            readonly(&self.organization),
            readonly(&self.interface_index),
            writable(&self.implementation_index),
            readonly(implementation_version),
            readonly(&pin.program),
            readonly(&program_data),
            readonly(&SYSTEM_PROGRAM),
        ];
        let args = [&version.major.0[..], &version.minor.0, &version.patch.0, &pin.deployment_slot.to_le_bytes()];

        Ok(instruction("set_builder_pin", &args, accounts))
    }
}

pub(crate) fn instruction(name: &str, args: &[&[u8]], accounts: Vec<Meta>) -> RegistryInstruction {
    RegistryInstruction { accounts, data: [instruction_discriminator(name).as_slice(), &args.concat()].concat() }
}

/// The Anchor discriminator of the instruction `name`: the first 8 bytes of `sha256("global:<name>")`.
pub fn instruction_discriminator(name: &str) -> [u8; 8] {
    let digest: [u8; 32] = Sha256::digest(format!("global:{name}").as_bytes()).into();
    let [a, b, c, d, e, f, g, h, ..] = digest;

    [a, b, c, d, e, f, g, h]
}

/// A borsh `Vec<u8>`: a `u32` length, then the bytes. `None` when the length does not fit a `u32`.
pub fn borsh_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    let len = u32::try_from(bytes.len()).ok()?;

    Some([&len.to_le_bytes()[..], bytes].concat())
}

fn meta(address: &Address, role: AccountRole) -> Meta {
    Meta { address: *address, role }
}

pub(crate) fn readonly(address: &Address) -> Meta {
    meta(address, AccountRole::Readonly)
}

pub(crate) fn writable(address: &Address) -> Meta {
    meta(address, AccountRole::Writable)
}

pub(crate) fn signer(address: &Address) -> Meta {
    meta(address, AccountRole::ReadonlySigner)
}

pub(crate) fn writable_signer(address: &Address) -> Meta {
    meta(address, AccountRole::WritableSigner)
}
