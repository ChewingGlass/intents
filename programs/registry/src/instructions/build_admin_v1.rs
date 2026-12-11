//! `build_admin_v1`: the registry's builder of its own administration (`DESIGN.md`, 4.10,
//! "Administration as intents"). Each `chewing.glass/sdp.registry.*` implementation calls it with one
//! variant of [`AdminChangeV1`]. The `builder` module builds each change.
//!
//! A builder refuses only what decides its text: an id that does not parse, and a document that
//! does not exist or has an ambiguous name. The registry instruction that the build holds checks
//! every authority and every state again when it runs, also when a Squads proposal executes later.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_builder::Build;

use crate::builder;
use crate::builder::refusal::finish;

/// The account of every change: the key that the registry checks.
#[derive(Accounts)]
pub struct BuildAdminV1 {
    pub authority: UncheckedAccount,
}

/// An implementation, such as `chewing.glass/bpf.program.upgrade@1.1.0`, and the interface that
/// approves it, such as `chewing.glass/program.upgrade`.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ApprovalChangeV1<'a> {
    pub interface: &'a [u8],
    pub implementation: &'a [u8],
}

/// A change to one version, such as `chewing.glass/bpf.program.upgrade@1.1.0`.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct VersionChangeV1<'a> {
    pub document: &'a [u8],
}

/// `deprecated` is a literal of each implementation. Clearing the mark ignores the replacement
/// and the end of life.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct DeprecationChangeV1<'a> {
    pub document: &'a [u8],
    pub deprecated: bool,
    pub replacement: Option<&'a [u8]>,
    /// Unix seconds.
    pub end_of_life: Option<u64>,
}

/// The role is `update` or `approve` of a document, or `organization` of an organization, which
/// `document` then names, such as `chewing.glass`.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct AuthorityChangeV1<'a> {
    pub document: &'a [u8],
    pub role: &'a [u8],
    pub new_authority: Option<Address>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ApprovalPolicyChangeV1<'a> {
    pub interface: &'a [u8],
    pub approve_new_versions: bool,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct DefinitionPausedChangeV1<'a> {
    pub document: &'a [u8],
    pub paused: bool,
}

/// The buffer whose document the change publishes.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct PublicationV1 {
    pub buffer: Address,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct NewOrganizationV1<'a> {
    pub name: &'a [u8],
    pub organization_authority: Address,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct LabelsAdditionV1<'a> {
    pub organization: &'a [u8],
    pub list: &'a [u8],
    pub addresses: Vec<[u8; 32]>,
    pub labels: Vec<String>,
    pub kinds: Vec<String>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct LabelsRemovalV1<'a> {
    pub organization: &'a [u8],
    pub list: &'a [u8],
    pub addresses: Vec<[u8; 32]>,
}

/// One administration change. Its borsh tag is the byte after the discriminator, and each
/// implementation document states it as a literal, so a new variant goes at the end.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum AdminChangeV1<'a> {
    Approve(ApprovalChangeV1<'a>),
    Unapprove(ApprovalChangeV1<'a>),
    SetHead(VersionChangeV1<'a>),
    Remove(VersionChangeV1<'a>),
    SetDeprecation(DeprecationChangeV1<'a>),
    SetAuthority(AuthorityChangeV1<'a>),
    SetApprovalPolicy(ApprovalPolicyChangeV1<'a>),
    SetDefinitionPaused(DefinitionPausedChangeV1<'a>),
    Publish(PublicationV1),
    CreateOrganization(NewOrganizationV1<'a>),
    AddLabels(LabelsAdditionV1<'a>),
    RemoveLabels(LabelsRemovalV1<'a>),
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildAdminV1Args<'a> {
    pub change: AdminChangeV1<'a>,
    pub bumps: &'a [u8],
}

pub fn build_admin_v1(ctx: &mut Context<BuildAdminV1>, args: BuildAdminV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let header_size = <BuildAdminV1 as TryAccounts>::HEADER_SIZE;
    let mut build = Build::new(ctx.program_id, header_size, &remaining, args.bumps)?;
    let authority = ctx.accounts.authority.address();

    let built = match &args.change {
        AdminChangeV1::Approve(change) => builder::approve::approve(&mut build, authority, change),
        AdminChangeV1::Unapprove(change) => builder::unapprove::unapprove(&mut build, authority, change),
        AdminChangeV1::SetHead(change) => builder::set_head::set_head(&mut build, authority, change),
        AdminChangeV1::Remove(change) => builder::remove::remove(&mut build, authority, change),
        AdminChangeV1::SetDeprecation(change) => {
            builder::set_deprecation::set_deprecation(&mut build, authority, change)
        }
        AdminChangeV1::SetAuthority(change) => builder::set_authority::set_authority(&mut build, authority, change),
        AdminChangeV1::SetApprovalPolicy(change) => {
            builder::set_approval_policy::set_policy(&mut build, authority, change)
        }
        AdminChangeV1::SetDefinitionPaused(change) => {
            builder::set_definition_paused::set_paused(&mut build, authority, change)
        }
        AdminChangeV1::Publish(change) => builder::publish::publish(&mut build, authority, change),
        AdminChangeV1::CreateOrganization(change) => {
            builder::create_organization::create_organization(&mut build, authority, change)
        }
        AdminChangeV1::AddLabels(change) => builder::change_labels::add_labels(&mut build, authority, change),
        AdminChangeV1::RemoveLabels(change) => builder::change_labels::remove_labels(&mut build, authority, change),
    };

    finish(built, build)
}
