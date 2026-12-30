//! The instructions of the registry, as a client builds them, and the addresses of its accounts.

use anchor_lang::solana_program::instruction::Instruction;
use anchor_lang::{Address, Id, InstructionData, ToAccountMetas};
use intents_spec::wire::{DocumentIdV1, DocumentKind, SemverV1};
use registry::{accounts, instruction};
// Anchor puts no nested accounts struct in `accounts`. It keeps the client struct in this module.
use registry::__client_accounts_upgradeauthority as upgrade_authority_accounts;
use registry::{
    ApprovalUpdate, ConfigChange, CreateOrganizationArgs, IndexUpdate, InitializeConfigArgs, SetBuilderPinArgs,
    SetDeprecationArgs, VersionArgs, WriteBufferArgs,
};

pub fn system_program() -> Address {
    anchor_lang::programs::System::id()
}

pub fn name_hash(name: &str) -> [u8; 32] {
    anchor_lang::sha256(name.as_bytes())
}

pub fn upgradeable_loader() -> Address {
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111")
}

pub fn config_address() -> Address {
    Address::find_program_address(&[b"config"], &registry::ID).0
}

pub fn program_data_address() -> Address {
    Address::find_program_address(&[registry::ID.as_ref()], &upgradeable_loader()).0
}

pub fn organization_address(name: &str) -> Address {
    Address::find_program_address(&[b"org", &name_hash(name)], &registry::ID).0
}

pub fn index_address(kind: DocumentKind, organization: &Address, name: &str) -> Address {
    Address::find_program_address(&[b"index", &[kind.into()], organization.as_ref(), &name_hash(name)], &registry::ID).0
}

/// The version account of a document, or `None` for an intent, which has none.
pub fn version_address(kind: DocumentKind, organization: &Address, name: &str, version: &SemverV1) -> Option<Address> {
    let seed: &[u8] = match kind {
        DocumentKind::Interface => b"interface",
        DocumentKind::Implementation => b"implementation",
        DocumentKind::Circuit => b"circuit",
        DocumentKind::Intent | DocumentKind::GuardConfig | DocumentKind::GuardCounter => return None,
    };
    let seeds: [&[u8]; 6] =
        [seed, organization.as_ref(), &name_hash(name), &version.major.0, &version.minor.0, &version.patch.0];

    Some(Address::find_program_address(&seeds, &registry::ID).0)
}

/// The version account of the document that `id` names, such as the interface version that an
/// implementation implements.
pub fn version_account(kind: DocumentKind, id: &DocumentIdV1) -> Option<Address> {
    let seeds = intents_spec::version_seeds(kind, id)?;

    Some(Address::find_program_address(&seeds, &registry::ID).0)
}

pub fn version(major: u16, minor: u16, patch: u16) -> SemverV1 {
    SemverV1 { major: major.into(), minor: minor.into(), patch: patch.into() }
}

pub fn version_from_account(stored: registry::state::wire::SemverV1) -> SemverV1 {
    version(stored.major.get(), stored.minor.get(), stored.patch.get())
}

pub fn buffer_address(writer: &Address, buffer_id: u32) -> Address {
    Address::find_program_address(&[b"buffer", writer.as_ref(), &buffer_id.to_le_bytes()], &registry::ID).0
}

fn registry_instruction(data: Vec<u8>, accounts: impl ToAccountMetas) -> Instruction {
    Instruction::new_with_bytes(registry::ID, &data, accounts.to_account_metas(None))
}

pub fn initialize_config(
    payer: &Address,
    upgrade_authority: &Address,
    admin: &Address,
    pause_authority: &Address,
    pause_admin: &Address,
) -> Instruction {
    let args = InitializeConfigArgs { admin: *admin, pause_authority: *pause_authority, pause_admin: *pause_admin };

    registry_instruction(
        instruction::InitializeConfig { args }.data(),
        accounts::InitializeConfig {
            payer: *payer,
            upgrade: upgrade_authority_accounts::UpgradeAuthority {
                authority: *upgrade_authority,
                program_data: program_data_address(),
            },
            config: config_address(),
            system_program: system_program(),
        },
    )
}

pub fn set_config(admin: &Address, change: ConfigChange) -> Instruction {
    registry_instruction(
        instruction::SetConfig { change }.data(),
        accounts::ChangeConfig { config: config_address(), admin: *admin },
    )
}

pub fn set_registry_admin(admin: &Address, new_admin: &Address) -> Instruction {
    set_config(admin, ConfigChange { admin: Some(*new_admin), organizations_gated: None })
}

pub fn set_organizations_gated(admin: &Address, gated: bool) -> Instruction {
    set_config(admin, ConfigChange { admin: None, organizations_gated: Some(gated) })
}

pub fn set_definition_paused(pause_authority: &Address, index: &Address, paused: bool) -> Instruction {
    registry_instruction(
        instruction::SetDefinitionPaused { paused }.data(),
        accounts::SetDefinitionPaused { config: config_address(), pause_authority: *pause_authority, index: *index },
    )
}

pub fn set_definition_pause_authority(pause_admin: &Address, new_pause_authority: &Address) -> Instruction {
    registry_instruction(
        instruction::SetDefinitionPauseAuthority { new_pause_authority: *new_pause_authority }.data(),
        accounts::SetDefinitionPauseAuthority { config: config_address(), pause_admin: *pause_admin },
    )
}

pub fn set_definition_pause_admin(upgrade_authority: &Address, pause_admin: &Address) -> Instruction {
    registry_instruction(
        instruction::SetDefinitionPauseAdmin { pause_admin: *pause_admin }.data(),
        accounts::SetDefinitionPauseAdmin {
            config: config_address(),
            upgrade: upgrade_authority_accounts::UpgradeAuthority {
                authority: *upgrade_authority,
                program_data: program_data_address(),
            },
        },
    )
}

pub fn create_organization(payer: &Address, creator: &Address, name: &str, authority: &Address) -> Instruction {
    let organization = organization_address(name);
    let args = CreateOrganizationArgs { name_hash: name_hash(name), name: name.as_bytes(), authority: *authority };
    let data = instruction::CreateOrganization { args };

    registry_instruction(
        data.data(),
        accounts::CreateOrganization {
            payer: *payer,
            creator: *creator,
            config: config_address(),
            organization,
            system_program: system_program(),
        },
    )
}

pub fn set_organization_authority(organization: &Address, authority: &Address, new_authority: &Address) -> Instruction {
    registry_instruction(
        instruction::SetOrganizationAuthority { new_authority: *new_authority }.data(),
        accounts::SetOrganizationAuthority { organization: *organization, authority: *authority },
    )
}

/// The signer, the organization that resolves its authority, and the index that changes.
pub struct IndexChange {
    pub authority: Address,
    pub organization: Address,
    pub index: Address,
}

impl IndexChange {
    pub fn update_index(&self, update: IndexUpdate, replacement: Option<Address>) -> Instruction {
        let accounts = accounts::UpdateIndex {
            authority: self.authority,
            organization: self.organization,
            index: self.index,
            replacement,
        };

        registry_instruction(instruction::UpdateIndex { update }.data(), accounts)
    }

    fn update_approvals(&self, update: ApprovalUpdate) -> Instruction {
        let accounts =
            accounts::UpdateApprovals { authority: self.authority, organization: self.organization, index: self.index };

        registry_instruction(instruction::UpdateApprovals { update }.data(), accounts)
    }

    pub fn set_update_authority(&self, new_authority: &Address) -> Instruction {
        self.update_index(IndexUpdate::SetUpdateAuthority(*new_authority), None)
    }

    pub fn set_approve_authority(&self, new_authority: &Address) -> Instruction {
        self.update_approvals(ApprovalUpdate::SetApproveAuthority(*new_authority))
    }

    pub fn set_approval_policy(&self, approve_new_versions: bool) -> Instruction {
        self.update_approvals(ApprovalUpdate::SetApprovalPolicy(approve_new_versions))
    }

    pub fn set_head(&self, version: &SemverV1) -> Instruction {
        self.update_index(IndexUpdate::SetHead(version_args(version)), None)
    }

    pub fn set_deprecation(&self, deprecated: bool, replacement: Option<Address>, end_of_life: u64) -> Instruction {
        self.update_index(IndexUpdate::SetDeprecation(SetDeprecationArgs { deprecated, end_of_life }), replacement)
    }
}

pub fn version_args(version: &SemverV1) -> VersionArgs {
    VersionArgs { major: version.major.get(), minor: version.minor.get(), patch: version.patch.get() }
}

pub fn write_buffer(writer: &Address, buffer_id: u32, document_len: u16, offset: u16, bytes: &[u8]) -> Instruction {
    let data = instruction::WriteBuffer { args: WriteBufferArgs { buffer_id, document_len, offset, bytes } };
    let accounts = accounts::WriteBuffer {
        writer: *writer,
        buffer: buffer_address(writer, buffer_id),
        system_program: system_program(),
    };

    registry_instruction(data.data(), accounts)
}

pub fn close_buffer(writer: &Address, buffer: &Address) -> Instruction {
    registry_instruction(instruction::CloseBuffer {}.data(), accounts::CloseBuffer { writer: *writer, buffer: *buffer })
}

/// The accounts of `publish`. `interface_index` is set when `index` is an implementation's.
#[derive(Clone)]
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
    /// For an interface, its live versions beside the new one in its major.
    pub lower_version: Option<Address>,
    pub higher_version: Option<Address>,
}

/// `publish` of the document of `kind`, `name` and `version` that hashes to `document_hash`.
pub fn publish(
    publication: &Publication,
    document_hash: [u8; 32],
    kind: registry::PublishedKind,
    name: &str,
    version: &SemverV1,
) -> Instruction {
    let accounts = accounts::Publish {
        payer: publication.payer,
        authority: publication.authority,
        organization: publication.organization,
        index: publication.index,
        buffer: publication.buffer,
        buffer_writer: publication.buffer_writer,
        version: publication.version,
        interface_index: publication.interface_index,
        interface_version: publication.interface_version,
        system_program: system_program(),
        lower_version: publication.lower_version,
        higher_version: publication.higher_version,
    };

    let id = DocumentIdV1 { publisher: Default::default(), name_hash: name_hash(name), version: *version };
    let args = registry::PublishArgs::new(document_hash, kind, &id);

    registry_instruction(instruction::Publish { args }.data(), accounts)
}

/// The accounts of `remove`: the version account goes, and its rent goes to `recipient`.
pub struct Removal {
    pub authority: Address,
    pub organization: Address,
    pub index: Address,
    pub version: Address,
    pub recipient: Address,
}

pub fn remove(removal: &Removal, version: &SemverV1) -> Instruction {
    let data = instruction::Remove { args: version_args(version) };
    let accounts = accounts::Remove {
        authority: removal.authority,
        organization: removal.organization,
        index: removal.index,
        version: removal.version,
        recipient: removal.recipient,
    };

    registry_instruction(data.data(), accounts)
}

/// A builder program and the slot of its deployment.
pub struct DeployedBuilder {
    pub program: Address,
    pub program_data: Address,
    pub slot: u64,
}

/// An approval by the interface's approve authority. `organization` is the interface's.
pub struct Approval {
    pub authority: Address,
    pub organization: Address,
    pub interface_index: Address,
    pub implementation_index: Address,
}

impl Approval {
    pub fn approve(&self, payer: &Address, version: &SemverV1) -> Instruction {
        let accounts = accounts::Approve {
            payer: *payer,
            authority: self.authority,
            organization: self.organization,
            interface_index: self.interface_index,
            implementation_index: self.implementation_index,
            system_program: system_program(),
        };

        registry_instruction(instruction::Approve { args: version_args(version) }.data(), accounts)
    }

    /// Pins the published `version`, whose document account is `document`, to a builder deployment.
    pub fn set_builder_pin(&self, document: &Address, version: &SemverV1, pin: &DeployedBuilder) -> Instruction {
        let accounts = accounts::SetBuilderPin {
            payer: self.authority,
            authority: self.authority,
            organization: self.organization,
            interface_index: self.interface_index,
            implementation_index: self.implementation_index,
            implementation_version: *document,
            builder: pin.program,
            program_data: pin.program_data,
            system_program: system_program(),
        };
        let args = SetBuilderPinArgs { version: version_args(version), deployment_slot: pin.slot };

        registry_instruction(instruction::SetBuilderPin { args }.data(), accounts)
    }

    pub fn unlist(&self, recipient: &Address) -> Instruction {
        let accounts = accounts::Unlist {
            authority: self.authority,
            organization: self.organization,
            interface_index: self.interface_index,
            implementation_index: self.implementation_index,
            recipient: *recipient,
        };

        registry_instruction(instruction::Unlist {}.data(), accounts)
    }

    pub fn unapprove_version(&self, version: &SemverV1) -> Instruction {
        let accounts = accounts::UnapproveVersion {
            authority: self.authority,
            organization: self.organization,
            interface_index: self.interface_index,
            implementation_index: self.implementation_index,
        };

        registry_instruction(instruction::UnapproveVersion { args: version_args(version) }.data(), accounts)
    }
}

/// The registry's executor PDA of the scope guard. Only `execute` signs as it.
pub fn guard_executor() -> Address {
    let seeds: [&[u8]; 2] = [intents_spec::registry::guard_hook::EXECUTOR_SEED, scope_guard::ID.as_ref()];

    Address::find_program_address(&seeds, &registry::ID).0
}

/// The scope guard accounts of a schedule or a cancel of `wallet` under `scope`.
pub struct GuardCounter {
    pub scope: Address,
    pub wallet: Address,
    pub counter: Address,
}

/// The registry's `guard_cancel` of `action` by `authority`, with the executor as a signer.
pub fn guard_cancel(target: &GuardCounter, authority: &Address, action: Vec<u8>) -> Instruction {
    let accounts = accounts::GuardCancel {
        guard: scope_guard::ID,
        executor: guard_executor(),
        authority: *authority,
        scope: target.scope,
        wallet: target.wallet,
        counter: target.counter,
    };

    registry_instruction(instruction::GuardCancel { action }.data(), accounts)
}
