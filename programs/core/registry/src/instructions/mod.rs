//! One file per instruction: its accounts, its arguments, and its handler. An instruction that
//! shares the accounts of another imports them from that instruction's file.
//!
//! The accounts struct holds every check that reads only the accounts and the arguments. A handler
//! checks only what it computes, and what depends on an account that it creates.
//!
//! An `#[instruction(_args: ...)]` argument has an underscore, because Anchor's exit hook binds it
//! and does not read it.

pub mod add_labels;
pub mod approve;
pub mod build_admin_v1;
pub mod check_direct;
pub mod check_render;
pub mod close_buffer;
pub mod create_organization;
pub mod create_own_scope;
pub mod create_scope;
pub mod ensure_scope_guard;
pub mod execute;
pub mod guard_cancel;
pub mod guard_cancel_by_version;
pub mod guard_schedule;
pub mod initialize_config;
pub mod publish;
pub mod remove;
pub mod remove_labels;
pub mod set_builder_pin;
pub mod set_config;
pub mod set_definition_pause_admin;
pub mod set_definition_pause_authority;
pub mod set_definition_paused;
pub mod set_organization_authority;
pub mod set_scope_defaults;
pub mod unapprove_version;
pub mod unlist;
pub mod update_approvals;
pub mod update_index;
pub mod update_scope;
pub mod write_buffer;

pub use add_labels::*;
pub use approve::*;
pub use build_admin_v1::*;
pub use check_direct::*;
pub use check_render::*;
pub use close_buffer::*;
pub use create_organization::*;
pub use create_own_scope::*;
pub use create_scope::*;
pub use ensure_scope_guard::*;
pub use execute::*;
pub use guard_cancel::*;
pub use guard_cancel_by_version::*;
pub use guard_schedule::*;
pub use initialize_config::*;
pub use publish::*;
pub use remove::*;
pub use remove_labels::*;
pub use set_builder_pin::*;
pub use set_config::*;
pub use set_definition_pause_admin::*;
pub use set_definition_pause_authority::*;
pub use set_definition_paused::*;
pub use set_organization_authority::*;
pub use set_scope_defaults::*;
pub use unapprove_version::*;
pub use unlist::*;
pub use update_approvals::*;
pub use update_index::*;
pub use update_scope::*;
pub use write_buffer::*;

use anchor_lang::prelude::*;

use crate::state::semver;
use crate::state::wire::SemverV1;

/// The version that `update_index`, `remove`, `approve` and `unapprove_version` name.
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
