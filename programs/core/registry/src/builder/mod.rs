//! The registry's builders of its own administration: approvals, heads, removals, deprecations,
//! authorities, the approval policy, and publishing. Each change names its documents by id, such as
//! `chewing.glass/bpf.program.upgrade@1.1.0`. A builder derives each account from the SHA-256 of that text, so
//! the id in the message is the document that the change touches.
//!
//! `build_admin_v1` runs each builder, and takes only the authority as an account.
//! The static `registry.setDefinitionPauseAuthority` recipe takes the pause admin as its signer.

pub mod accounts;
pub mod allow_only;
pub mod approve;
pub mod change_labels;
pub mod create_organization;
pub mod document_id;
pub mod publish;
pub mod refusal;
pub mod remove;
pub mod scope_entries;
pub mod scope_entry_parts;
pub mod set_approval_policy;
pub mod set_authority;
pub mod set_definition_paused;
pub mod set_deprecation;
pub mod set_head;
pub mod text;
pub mod unapprove;
pub mod update_scope;

use crate::state::wire::SemverV1;
use crate::VersionArgs;

pub(crate) fn version_args(version: &SemverV1) -> VersionArgs {
    VersionArgs { major: version.major.get(), minor: version.minor.get(), patch: version.patch.get() }
}
