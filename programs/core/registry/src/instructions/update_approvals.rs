use anchor_lang::prelude::*;
use intents_spec::wire::DocumentKind;

use crate::error::RegistryError;
use crate::state::index::IndexAccount;
use crate::state::organization::OrganizationV1;
use crate::state::wire::PodBool;

/// A change to an interface index by its approve authority. `organization` is the index's own,
/// which resolves an authority of `Address::default()`.
#[derive(Accounts)]
pub struct UpdateApprovals {
    #[account(address = index.approve_authority(&organization) @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(address = index.organization @ RegistryError::WrongAccount)]
    pub organization: Account<OrganizationV1>,
    #[account(mut, constraint = index.kind()? == DocumentKind::Interface @ RegistryError::WrongIndexKind)]
    pub index: IndexAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum ApprovalUpdate {
    SetApproveAuthority(Address),
    /// Whether `publish` approves a new version of an approved implementation. It does not change
    /// a version that is published already.
    SetApprovalPolicy(bool),
}

pub fn update_approvals(ctx: &mut Context<UpdateApprovals>, update: ApprovalUpdate) -> Result<()> {
    let index = &mut ctx.accounts.index;

    match update {
        ApprovalUpdate::SetApproveAuthority(new_authority) => index.approve_authority = new_authority,
        ApprovalUpdate::SetApprovalPolicy(approve_new_versions) => {
            index.approve_new_versions = PodBool::from(approve_new_versions);
        }
    }

    Ok(())
}
