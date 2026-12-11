//! One file per instruction: its accounts, its arguments, and its handler. An instruction that
//! shares the accounts of another imports them from that instruction's file.
//!
//! The accounts struct holds every check that reads only the accounts and the arguments. A handler
//! checks only what it computes, and what depends on an account that it creates.

pub mod add_labels;
pub mod approve;
pub mod begin_inner_intent;
pub mod begin_intent;
pub mod build_admin_v1;
pub mod close_buffer;
pub mod close_document_account;
pub mod create_organization;
pub mod end_intent;
pub mod initialize_config;
pub mod label_bunker_vault;
pub mod migrate_config;
pub mod publish;
pub mod remove;
pub mod remove_labels;
pub mod set_config;
pub mod set_definition_pause_authority;
pub mod set_definition_paused;
pub mod set_organization_authority;
pub mod unapprove;
pub mod update_approvals;
pub mod update_index;
pub mod write_buffer;

pub use add_labels::*;
pub use approve::*;
pub use begin_inner_intent::*;
pub use begin_intent::*;
pub use build_admin_v1::*;
pub use close_buffer::*;
pub use close_document_account::*;
pub use create_organization::*;
pub use end_intent::*;
pub use initialize_config::*;
pub use label_bunker_vault::*;
pub use migrate_config::*;
pub use publish::*;
pub use remove::*;
pub use remove_labels::*;
pub use set_config::*;
pub use set_definition_pause_authority::*;
pub use set_definition_paused::*;
pub use set_organization_authority::*;
pub use unapprove::*;
pub use update_approvals::*;
pub use update_index::*;
pub use write_buffer::*;

use anchor_lang::prelude::*;

use crate::state::semver;
use crate::state::wire::SemverV1;

/// The version that `update_index`, `remove`, `approve` and `unapprove` name.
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
