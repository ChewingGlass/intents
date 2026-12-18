//! The registry of intents: organizations, interfaces, implementations, their versions and
//! approvals, and the intent checks: `execute`, the verifier's `check_render_v1` and
//! `check_direct_v1`, and the Squads hook path `begin_inner_intent` and `end_intent`.
//! `packages/intents/DESIGN.md`, sections 4.6 and 4.10, gives the design. The registry renders
//! and checks an intent. It holds no key and verifies no signature.
//!
//! An update authority or an approve authority of `Address::default()` means the organization
//! authority, so an index follows a change of the organization authority. Each instruction that
//! checks such an authority takes the organization that resolves it.

use anchor_lang::prelude::*;

mod builder;
mod error;
pub mod instructions;
pub mod intent_args;
mod limits;
pub mod state;
mod verify;

extern crate alloc;

pub use error::RegistryError;
pub use instructions::*;
pub use verify::{SegmentLayout, UncheckedOutputs};

declare_id!("RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky");

/// The genesis hash of the cluster that this deployment serves, by the build's feature.
#[cfg(feature = "devnet")]
pub const CLUSTER: intents_spec::Address = intents_spec::chain::cluster::DEVNET;
#[cfg(all(feature = "testnet", not(feature = "devnet")))]
pub const CLUSTER: intents_spec::Address = intents_spec::chain::cluster::TESTNET;
#[cfg(not(any(feature = "devnet", feature = "testnet")))]
pub const CLUSTER: intents_spec::Address = intents_spec::chain::cluster::MAINNET;

#[program]
pub mod registry {
    use super::*;

    pub fn initialize_config(ctx: &mut Context<InitializeConfig>, args: InitializeConfigArgs) -> Result<()> {
        instructions::initialize_config(ctx, args)
    }

    pub fn add_labels(ctx: &mut Context<AddLabels>, args: ChangeLabelsArgs) -> Result<()> {
        instructions::add_labels(ctx, args)
    }

    pub fn remove_labels(ctx: &mut Context<RemoveLabels>, args: RemoveLabelsArgs) -> Result<()> {
        instructions::remove_labels(ctx, args)
    }

    pub fn set_config(ctx: &mut Context<ChangeConfig>, change: ConfigChange) -> Result<()> {
        instructions::set_config(ctx, change)
    }

    pub fn scope_create(ctx: &mut Context<CreateScope>, args: CreateScopeArgs) -> Result<()> {
        instructions::scope_create(ctx, args)
    }

    pub fn scope_widen(ctx: &mut Context<LoosenScope>, args: Vec<ScopeEntryArgs>) -> Result<()> {
        instructions::scope_widen(ctx, args)
    }

    pub fn scope_narrow(ctx: &mut Context<ChangeScope>, args: NarrowScopeArgs) -> Result<()> {
        instructions::scope_narrow(ctx, args)
    }

    pub fn scope_set_maximum_age(ctx: &mut Context<LoosenScope>, seconds: u32) -> Result<()> {
        instructions::scope_set_maximum_age(ctx, seconds)
    }

    pub fn scope_add_guard(ctx: &mut Context<ChangeScope>, guard: ScopeGuardArgs) -> Result<()> {
        instructions::scope_add_guard(ctx, guard)
    }

    pub fn scope_remove_guard(ctx: &mut Context<LoosenScope>, program: Address) -> Result<()> {
        instructions::scope_remove_guard(ctx, program)
    }

    pub fn scope_set_follows(ctx: &mut Context<LoosenScope>, follows: Option<Address>) -> Result<()> {
        instructions::scope_set_follows(ctx, follows)
    }

    pub fn scope_set_lock(ctx: &mut Context<ChangeScope>, lock: u8) -> Result<()> {
        instructions::scope_set_lock(ctx, lock)
    }

    pub fn scope_set_authority(ctx: &mut Context<LoosenScope>, authority: Address) -> Result<()> {
        instructions::scope_set_authority(ctx, authority)
    }

    pub fn scope_set_loosen_delay(ctx: &mut Context<LoosenScope>, hours: u16) -> Result<()> {
        instructions::scope_set_loosen_delay(ctx, hours)
    }

    pub fn scope_cancel_change(ctx: &mut Context<CancelScopeChange>) -> Result<()> {
        instructions::scope_cancel_change(ctx)
    }

    pub fn set_scope_defaults(ctx: &mut Context<SetScopeDefaults>, args: SetScopeDefaultsArgs) -> Result<()> {
        instructions::set_scope_defaults(ctx, args)
    }

    pub fn create_own_scope(ctx: &mut Context<CreateOwnScope>) -> Result<()> {
        instructions::create_own_scope(ctx)
    }

    pub fn set_definition_paused(ctx: &mut Context<SetDefinitionPaused>, paused: bool) -> Result<()> {
        instructions::set_definition_paused(ctx, paused)
    }

    pub fn set_definition_pause_authority(
        ctx: &mut Context<SetDefinitionPauseAuthority>,
        new_pause_authority: Address,
    ) -> Result<()> {
        instructions::set_definition_pause_authority(ctx, new_pause_authority)
    }

    pub fn set_definition_pause_admin(ctx: &mut Context<SetDefinitionPauseAdmin>, pause_admin: Address) -> Result<()> {
        instructions::set_definition_pause_admin(ctx, pause_admin)
    }

    #[access_control(args.check_name())]
    pub fn create_organization(ctx: &mut Context<CreateOrganization>, args: CreateOrganizationArgs<'_>) -> Result<()> {
        instructions::create_organization(ctx, args)
    }

    pub fn set_organization_authority(
        ctx: &mut Context<SetOrganizationAuthority>,
        new_authority: Address,
    ) -> Result<()> {
        instructions::set_organization_authority(ctx, new_authority)
    }

    #[access_control(args.check_document_len())]
    pub fn write_buffer(ctx: &mut Context<WriteBuffer>, args: WriteBufferArgs<'_>) -> Result<()> {
        instructions::write_buffer(ctx, args)
    }

    pub fn close_buffer(ctx: &mut Context<CloseBuffer>) -> Result<()> {
        instructions::close_buffer(ctx)
    }

    pub fn publish(ctx: &mut Context<Publish>, document_hash: [u8; 32]) -> Result<()> {
        instructions::publish(ctx, document_hash)
    }

    #[access_control(ctx.accounts.check_replacement(&update))]
    pub fn update_index(ctx: &mut Context<UpdateIndex>, update: IndexUpdate) -> Result<()> {
        instructions::update_index(ctx, update)
    }

    pub fn update_approvals(ctx: &mut Context<UpdateApprovals>, update: ApprovalUpdate) -> Result<()> {
        instructions::update_approvals(ctx, update)
    }

    pub fn remove(ctx: &mut Context<Remove>, args: VersionArgs) -> Result<()> {
        instructions::remove(ctx, args)
    }

    pub fn approve(ctx: &mut Context<Approve>, args: VersionArgs) -> Result<()> {
        instructions::approve(ctx, args)
    }

    #[access_control(ctx.accounts.check_pin(&args))]
    pub fn set_builder_pin(ctx: &mut Context<SetBuilderPin>, args: SetBuilderPinArgs) -> Result<()> {
        instructions::set_builder_pin(ctx, args)
    }

    #[access_control(ctx.accounts.check_implementation(version.as_ref()))]
    pub fn unapprove(ctx: &mut Context<Unapprove>, version: Option<VersionArgs>) -> Result<()> {
        instructions::unapprove(ctx, version)
    }

    /// Checks instructions passed as data, which the calling program runs by CPI, and writes their
    /// guards to the intent scratch account.
    pub fn begin_inner_intent(ctx: &mut Context<BeginInnerIntent>, args: BeginInnerIntentArgs<'_>) -> Result<()> {
        instructions::begin_inner_intent(ctx, args)
    }

    /// Evaluates the guards that a begin call wrote, after the instructions, and closes the
    /// intent scratch account to its payer.
    pub fn end_intent(ctx: &mut Context<EndIntent>) -> Result<()> {
        instructions::end_intent(ctx)
    }

    /// Builds each step and runs its instructions by CPI, under the step's postconditions.
    pub fn execute(ctx: &mut Context<Execute>, args: ExecuteArgs<'_>) -> Result<()> {
        instructions::execute(ctx, args)
    }

    /// Renders the text of one `execute` call and compares it with the text that the owner signed.
    pub fn check_render_v1(ctx: &mut Context<CheckRender>, args: CheckRenderArgs<'_>) -> Result<()> {
        instructions::check_render_v1(ctx, args)
    }

    /// Checks that a direct op's calls are what the implementation builds, and compares their text
    /// with the text that the owner signed.
    pub fn check_direct_v1(ctx: &mut Context<CheckDirect>, args: CheckDirectArgs<'_>) -> Result<()> {
        instructions::check_direct_v1(ctx, args)
    }

    pub fn build_admin_v1(ctx: &mut Context<BuildAdminV1>, args: BuildAdminV1Args<'_>) -> Result<()> {
        instructions::build_admin_v1(ctx, args)
    }
}
