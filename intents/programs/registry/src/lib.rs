//! The registry of SDP intents: organizations, interfaces, implementations, their versions and
//! approvals, and `verify_intent`. `packages/sdp-intents/DESIGN.md`, sections 4.6 and 4.10, gives
//! the design.
//!
//! An update authority or an approve authority of `Address::default()` means the organization
//! authority, so an index follows a change of the organization authority. Each instruction that
//! checks such an authority takes the organization that resolves it.

use anchor_lang::prelude::*;

mod builder;
mod error;
pub mod instructions;
mod limits;
pub mod state;
mod verify;

extern crate alloc;

pub use error::RegistryError;
pub use instructions::*;
pub use verify::{GuardPlace, SegmentLayout};

declare_id!("RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky");

/// The genesis hash of the cluster that this deployment serves, by the build's feature.
#[cfg(feature = "devnet")]
pub const CLUSTER: sdp_intents_spec::Address = sdp_intents_spec::cluster::DEVNET;
#[cfg(all(feature = "testnet", not(feature = "devnet")))]
pub const CLUSTER: sdp_intents_spec::Address = sdp_intents_spec::cluster::TESTNET;
#[cfg(not(any(feature = "devnet", feature = "testnet")))]
pub const CLUSTER: sdp_intents_spec::Address = sdp_intents_spec::cluster::MAINNET;

#[program]
pub mod registry {
    use super::*;

    pub fn initialize_config(ctx: &mut Context<InitializeConfig>, admin: Address) -> Result<()> {
        instructions::initialize_config(ctx, admin)
    }

    pub fn add_labels(ctx: &mut Context<AddLabels>, args: ChangeLabelsArgs) -> Result<()> {
        instructions::add_labels(ctx, args)
    }

    pub fn remove_labels(ctx: &mut Context<RemoveLabels>, args: RemoveLabelsArgs) -> Result<()> {
        instructions::remove_labels(ctx, args)
    }

    pub fn label_bunker_vault(ctx: &mut Context<LabelBunkerVault>, owner: Address) -> Result<()> {
        instructions::label_bunker_vault(ctx, owner)
    }

    pub fn set_registry_admin(ctx: &mut Context<ChangeConfig>, new_admin: Address) -> Result<()> {
        instructions::set_registry_admin(ctx, new_admin)
    }

    pub fn set_organizations_gated(ctx: &mut Context<ChangeConfig>, gated: bool) -> Result<()> {
        instructions::set_organizations_gated(ctx, gated)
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

    pub fn create_interface(ctx: &mut Context<CreateInterface>, args: CreateInterfaceArgs) -> Result<()> {
        instructions::create_interface(ctx, args)
    }

    pub fn create_implementation(
        ctx: &mut Context<CreateImplementation>,
        args: CreateImplementationArgs,
    ) -> Result<()> {
        instructions::create_implementation(ctx, args)
    }

    pub fn create_circuit(ctx: &mut Context<CreateCircuit>, args: CreateCircuitArgs) -> Result<()> {
        instructions::create_circuit(ctx, args)
    }

    pub fn set_update_authority(ctx: &mut Context<UpdateAuthorityChange>, new_authority: Address) -> Result<()> {
        instructions::set_update_authority(ctx, new_authority)
    }

    pub fn set_approve_authority(ctx: &mut Context<ApproveAuthorityChange>, new_authority: Address) -> Result<()> {
        instructions::set_approve_authority(ctx, new_authority)
    }

    pub fn set_approval_policy(ctx: &mut Context<ApproveAuthorityChange>, approve_new_versions: bool) -> Result<()> {
        instructions::set_approval_policy(ctx, approve_new_versions)
    }

    pub fn set_deprecation(ctx: &mut Context<SetDeprecation>, args: SetDeprecationArgs) -> Result<()> {
        instructions::set_deprecation(ctx, args)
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

    pub fn set_head(ctx: &mut Context<UpdateAuthorityChange>, args: VersionArgs) -> Result<()> {
        instructions::set_head(ctx, args)
    }

    pub fn remove(ctx: &mut Context<Remove>, args: VersionArgs) -> Result<()> {
        instructions::remove(ctx, args)
    }

    pub fn approve_implementation(ctx: &mut Context<ApproveImplementation>) -> Result<()> {
        instructions::approve_implementation(ctx)
    }

    pub fn unapprove_implementation(ctx: &mut Context<UnapproveImplementation>) -> Result<()> {
        instructions::unapprove_implementation(ctx)
    }

    pub fn approve_version(ctx: &mut Context<SetVersionApproval>, args: VersionArgs) -> Result<()> {
        instructions::approve_version(ctx, args)
    }

    pub fn unapprove_version(ctx: &mut Context<SetVersionApproval>, args: VersionArgs) -> Result<()> {
        instructions::unapprove_version(ctx, args)
    }

    pub fn verify_intent(ctx: &mut Context<VerifyIntent>, args: VerifyArgs<'_>) -> Result<()> {
        instructions::verify_intent(ctx, args)
    }

    /// `verify_intent` for instructions passed as data, which the calling program then runs by CPI.
    pub fn check_intent(ctx: &mut Context<CheckIntent>, args: CheckArgs<'_>) -> Result<()> {
        instructions::check_intent(ctx, args)
    }

    /// `check_intent`, then the intent's part of the message that a signer reads, as the return
    /// data, for a program that acts for a signed message.
    pub fn check_intent_message(ctx: &mut Context<CheckIntent>, args: CheckArgs<'_>) -> Result<()> {
        instructions::check_intent_message(ctx, args)
    }

    /// `check_intent`, then the SHA-256 of the intent's part of the message as the return data. A
    /// part may be longer than the return data holds, so a program that holds the signed message
    /// compares hashes.
    pub fn check_intent_digest(ctx: &mut Context<CheckIntent>, args: CheckArgs<'_>) -> Result<()> {
        instructions::check_intent_digest(ctx, args)
    }

    pub fn authorize_intent(ctx: &mut Context<CheckIntent>, args: AuthorizeIntentArgs<'_>) -> Result<()> {
        instructions::authorize_intent(ctx, args)
    }

    /// `authorize_intent` for a wallet that limits which intents it runs: a witness must match its
    /// intent output with the checks that run with it, never as unchecked instructions.
    pub fn authorize_checked_intent(ctx: &mut Context<CheckIntent>, args: AuthorizeIntentArgs<'_>) -> Result<()> {
        instructions::authorize_checked_intent(ctx, args)
    }

    /// The guards that `verify_intent` or a check wrote before the span, after it.
    pub fn assert_intent(ctx: &mut Context<AssertIntent>) -> Result<()> {
        instructions::assert_intent(ctx)
    }

    /// The guards that a check returned to the calling program, after the program ran the
    /// instructions.
    pub fn assert_guards(ctx: &mut Context<AssertGuards>, args: AssertGuardsArgs<'_>) -> Result<()> {
        instructions::assert_guards(ctx, args)
    }

    pub fn build_approve_v1(ctx: &mut Context<BuildRegistryChangeV1>, args: BuildApprovalV1Args<'_>) -> Result<()> {
        instructions::build_approve_v1(ctx, args)
    }

    pub fn build_unapprove_v1(ctx: &mut Context<BuildRegistryChangeV1>, args: BuildApprovalV1Args<'_>) -> Result<()> {
        instructions::build_unapprove_v1(ctx, args)
    }

    pub fn build_set_head_v1(
        ctx: &mut Context<BuildRegistryChangeV1>,
        args: BuildVersionChangeV1Args<'_>,
    ) -> Result<()> {
        instructions::build_set_head_v1(ctx, args)
    }

    pub fn build_remove_v1(ctx: &mut Context<BuildRegistryChangeV1>, args: BuildVersionChangeV1Args<'_>) -> Result<()> {
        instructions::build_remove_v1(ctx, args)
    }

    pub fn build_set_deprecation_v1(
        ctx: &mut Context<BuildRegistryChangeV1>,
        args: BuildSetDeprecationV1Args<'_>,
    ) -> Result<()> {
        instructions::build_set_deprecation_v1(ctx, args)
    }

    pub fn build_set_authority_v1(
        ctx: &mut Context<BuildRegistryChangeV1>,
        args: BuildSetAuthorityV1Args<'_>,
    ) -> Result<()> {
        instructions::build_set_authority_v1(ctx, args)
    }

    pub fn build_set_approval_policy_v1(
        ctx: &mut Context<BuildRegistryChangeV1>,
        args: BuildSetApprovalPolicyV1Args<'_>,
    ) -> Result<()> {
        instructions::build_set_approval_policy_v1(ctx, args)
    }

    pub fn build_publish_v1(ctx: &mut Context<BuildPublishV1>, args: BuildPublishV1Args<'_>) -> Result<()> {
        instructions::build_publish_v1(ctx, args)
    }

    pub fn build_create_organization_v1(
        ctx: &mut Context<BuildRegistryChangeV1>,
        args: BuildCreateOrganizationV1Args<'_>,
    ) -> Result<()> {
        instructions::build_create_organization_v1(ctx, args)
    }

    pub fn build_add_labels_v1(ctx: &mut Context<BuildRegistryChangeV1>, args: BuildAddLabelsV1Args<'_>) -> Result<()> {
        instructions::build_add_labels_v1(ctx, args)
    }

    pub fn build_remove_labels_v1(
        ctx: &mut Context<BuildRegistryChangeV1>,
        args: BuildRemoveLabelsV1Args<'_>,
    ) -> Result<()> {
        instructions::build_remove_labels_v1(ctx, args)
    }
}
