//! One file per instruction: its accounts, its arguments, and its handler. An instruction that
//! shares the accounts of another imports them from that instruction's file.
//!
//! The accounts struct holds every check that reads only the accounts and the arguments. A handler
//! checks only what it computes, and what depends on an account that it creates.

pub mod add_labels;
pub mod approve_implementation;
pub mod approve_version;
pub mod begin_inner_intent;
pub mod begin_intent;
pub mod build_approve_v1;
pub mod build_change_labels_v1;
pub mod build_create_organization_v1;
pub mod build_publish_v1;
pub mod build_remove_v1;
pub mod build_set_approval_policy_v1;
pub mod build_set_authority_v1;
pub mod build_set_definition_paused_v1;
pub mod build_set_deprecation_v1;
pub mod build_set_head_v1;
pub mod build_unapprove_v1;
pub mod close_buffer;
pub mod close_document_account;
pub mod create_circuit;
pub mod create_implementation;
pub mod create_interface;
pub mod create_organization;
pub mod end_intent;
pub mod initialize_config;
pub mod initialize_definition_pause;
pub mod label_bunker_vault;
pub mod publish;
pub mod remove;
pub mod remove_labels;
pub mod set_approval_policy;
pub mod set_approve_authority;
pub mod set_definition_pause_authority;
pub mod set_definition_paused;
pub mod set_deprecation;
pub mod set_head;
pub mod set_organization_authority;
pub mod set_organizations_gated;
pub mod set_registry_admin;
pub mod set_update_authority;
pub mod unapprove_implementation;
pub mod unapprove_version;
pub mod write_buffer;

pub use add_labels::*;
pub use approve_implementation::*;
pub use approve_version::*;
pub use begin_inner_intent::*;
pub use begin_intent::*;
pub use build_approve_v1::*;
pub use build_change_labels_v1::*;
pub use build_create_organization_v1::*;
pub use build_publish_v1::*;
pub use build_remove_v1::*;
pub use build_set_approval_policy_v1::*;
pub use build_set_authority_v1::*;
pub use build_set_definition_paused_v1::*;
pub use build_set_deprecation_v1::*;
pub use build_set_head_v1::*;
pub use build_unapprove_v1::*;
pub use close_buffer::*;
pub use close_document_account::*;
pub use create_circuit::*;
pub use create_implementation::*;
pub use create_interface::*;
pub use create_organization::*;
pub use end_intent::*;
pub use initialize_config::*;
pub use initialize_definition_pause::*;
pub use label_bunker_vault::*;
pub use publish::*;
pub use remove::*;
pub use remove_labels::*;
pub use set_approval_policy::*;
pub use set_approve_authority::*;
pub use set_definition_pause_authority::*;
pub use set_definition_paused::*;
pub use set_deprecation::*;
pub use set_head::*;
pub use set_organization_authority::*;
pub use set_organizations_gated::*;
pub use set_registry_admin::*;
pub use set_update_authority::*;
pub use unapprove_implementation::*;
pub use unapprove_version::*;
pub use write_buffer::*;

use anchor_lang::prelude::*;

use crate::state::semver;
use crate::state::wire::SemverV1;

/// The version that `set_head`, `remove`, `approve_version` and `unapprove_version` name.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct VersionArgs {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl VersionArgs {
    pub fn semver(&self) -> SemverV1 {
        semver(self.major, self.minor, self.patch)
    }
}
