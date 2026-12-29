//! `build_admin_v1`: the registry's builder of its own administration (`DESIGN.md`, 4.10,
//! "Administration as intents"). Each `chewing.glass/intents.registry.*` implementation calls it
//! with one variant of [`AdminChangeV1`]. The `builder` module builds each change.
//!
//! A builder refuses only what decides its text: an id that does not parse, and a document that
//! does not exist or has an ambiguous name. The registry instruction that the build holds checks
//! every authority and every state again when it runs, also when a Squads proposal executes later.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;
use intents_builder::Build;

use crate::builder;
use crate::builder::refusal::finish;
use crate::instructions::update_scope::MinimumAgeArgs;

/// The account of every change: the key that the registry checks.
#[derive(Accounts)]
pub struct BuildAdminV1 {
    pub authority: AddressOnly,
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

/// A new scope `["scope", creator, index]`. `lock` is `editable`, `narrowOnly` or `frozen`. Each
/// entry is `<rule>` or `<rule> where <input> <op> <value> and ...`, as `scope_entries` reads it.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeCreationV1<'a> {
    pub index: u16,
    pub authority: Address,
    pub lock: &'a [u8],
    pub maximum_age: u32,
    pub entries: Vec<String>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeWideningV1 {
    pub scope: Address,
    pub entries: Vec<String>,
}

/// `remove` names rules, and drops every entry of each. `replace` holds entries, and each one
/// replaces the limits of the one entry of its rule.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeNarrowingV1 {
    pub scope: Address,
    pub remove: Vec<String>,
    pub replace: Vec<String>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeLockChangeV1<'a> {
    pub scope: Address,
    pub lock: &'a [u8],
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeAgeChangeV1 {
    pub scope: Address,
    pub seconds: u32,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeVersionAgeChangeV1 {
    pub scope: Address,
    pub minimum: MinimumAgeArgs,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeGuardAdditionV1 {
    pub scope: Address,
    pub program: Address,
    pub config: Address,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeGuardRemovalV1 {
    pub scope: Address,
    pub program: Address,
}

/// `None` makes the scope follow no scope.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeFollowsChangeV1 {
    pub scope: Address,
    pub follows: Option<Address>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeAuthorityChangeV1 {
    pub scope: Address,
    pub new_authority: Address,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeDelayChangeV1 {
    pub scope: Address,
    pub hours: u16,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeChangeCancelV1 {
    pub scope: Address,
}

/// A value of an entry that a story action builds. `Text` holds no space. `Amount` prints `units`
/// at the decimals of `mint`.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum EntryValueV1<'a> {
    Nothing,
    Text { text: &'a [u8] },
    Address { address: Address },
    Amount { units: u64, mint: Address },
}

/// One entry: `start`, then each value followed by its text. The implementation states the texts,
/// and its inputs give the values.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeEntryAdditionV1<'a> {
    pub scope: Address,
    pub start: &'a [u8],
    pub first: EntryValueV1<'a>,
    pub after_first: &'a [u8],
    pub second: EntryValueV1<'a>,
    pub after_second: &'a [u8],
    pub third: EntryValueV1<'a>,
    pub end: &'a [u8],
}

/// The allow rules that a scope keeps: `start` followed by each value, such as `org:` and an
/// organization. Each value holds no space.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeAllowOnlyV1<'a> {
    pub scope: Address,
    pub start: &'a [u8],
    pub values: Vec<String>,
}

/// One entry for each of `items`, from the template `entry`. An item is words separated by one
/// space, such as an interface and the input that a limit names, and `{0}`, `{1}` and `{2}` in the
/// texts of the template stand for its words. The template's scope is the scope that widens.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeEntriesV1<'a> {
    pub items: Vec<String>,
    pub entry: ScopeEntryAdditionV1<'a>,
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
    CreateScope(ScopeCreationV1<'a>),
    WidenScope(ScopeWideningV1),
    NarrowScope(ScopeNarrowingV1),
    SetScopeLock(ScopeLockChangeV1<'a>),
    SetScopeMaximumAge(ScopeAgeChangeV1),
    AddScopeGuard(ScopeGuardAdditionV1),
    SetScopeAuthority(ScopeAuthorityChangeV1),
    SetScopeLoosenDelay(ScopeDelayChangeV1),
    CancelScopeChange(ScopeChangeCancelV1),
    RemoveScopeGuard(ScopeGuardRemovalV1),
    SetScopeFollows(ScopeFollowsChangeV1),
    SetScopeMinimumVersionAge(ScopeVersionAgeChangeV1),
    AddScopeEntry(ScopeEntryAdditionV1<'a>),
    AllowOnlyScopeEntries(ScopeAllowOnlyV1<'a>),
    AddScopeEntries(ScopeEntriesV1<'a>),
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildAdminV1Args<'a> {
    pub change: AdminChangeV1<'a>,
    pub bumps: &'a [u8],
}

pub fn build_admin_v1(ctx: &mut Context<BuildAdminV1>, args: BuildAdminV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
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
        AdminChangeV1::CreateScope(change) => builder::update_scope::create(&mut build, authority, change),
        AdminChangeV1::WidenScope(change) => builder::update_scope::widen(&mut build, authority, change),
        AdminChangeV1::NarrowScope(change) => builder::update_scope::narrow(&mut build, authority, change),
        AdminChangeV1::SetScopeLock(change) => builder::update_scope::set_lock(&mut build, authority, change),
        AdminChangeV1::SetScopeMaximumAge(change) => {
            builder::update_scope::set_maximum_age(&mut build, authority, change)
        }
        AdminChangeV1::AddScopeGuard(change) => builder::update_scope::add_guard(&mut build, authority, change),
        AdminChangeV1::SetScopeAuthority(change) => builder::update_scope::set_authority(&mut build, authority, change),
        AdminChangeV1::SetScopeLoosenDelay(change) => {
            builder::update_scope::set_loosen_delay(&mut build, authority, change)
        }
        AdminChangeV1::CancelScopeChange(change) => builder::update_scope::cancel_change(&mut build, authority, change),
        AdminChangeV1::RemoveScopeGuard(change) => builder::update_scope::remove_guard(&mut build, authority, change),
        AdminChangeV1::SetScopeFollows(change) => builder::update_scope::set_follows(&mut build, authority, change),
        AdminChangeV1::SetScopeMinimumVersionAge(change) => {
            builder::update_scope::set_minimum_version_age(&mut build, authority, change)
        }
        AdminChangeV1::AddScopeEntry(change) => builder::scope_entry_parts::add_entry(&mut build, authority, change),
        AdminChangeV1::AllowOnlyScopeEntries(change) => builder::allow_only::allow_only(&mut build, authority, change),
        AdminChangeV1::AddScopeEntries(change) => {
            builder::scope_entry_parts::add_entries(&mut build, authority, change)
        }
    };

    finish(built, build)
}
