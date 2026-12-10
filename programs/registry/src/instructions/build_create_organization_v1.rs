//! `chewing.glass/sdp.registry.createOrganization`: a creator takes an organization's name and names
//! its authority. While the config gates organizations, only the admin creates one. The rent payer
//! pays for the account.

use anchor_lang::prelude::*;
use anchor_lang::{Discriminator, InstructionData};
use sdp_intents_builder::{Build, RENT_PAYER};
use sdp_intents_spec::account_fixed;

use super::build_approve_v1::BuildRegistryChangeV1;
use super::create_organization::CreateOrganizationArgs;
use crate::builder::accounts::{organization_address, push_instruction, REGISTRY};
use crate::builder::refusal::{finish, Refusal, Stop};
use crate::state::config::RegistryConfigV1;
use crate::state::organization::{check_name, MAX_ORGANIZATION_NAME};
use crate::state::{owned_data, CONFIG_SEED};

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildCreateOrganizationV1Args<'a> {
    pub name: &'a [u8],
    pub organization_authority: Address,
    pub bumps: &'a [u8],
}

pub fn build_create_organization_v1(
    ctx: &mut Context<BuildRegistryChangeV1>,
    args: BuildCreateOrganizationV1Args<'_>,
) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let header_size = <BuildRegistryChangeV1 as TryAccounts>::HEADER_SIZE;
    let mut build = Build::new(ctx.program_id, header_size, &remaining, args.bumps)?;

    finish(create_organization(&mut build, ctx.accounts.authority.address(), &args), build)
}

fn create_organization(
    build: &mut Build<'_>,
    creator: &Address,
    args: &BuildCreateOrganizationV1Args<'_>,
) -> core::result::Result<(), Stop> {
    check_name(args.name, MAX_ORGANIZATION_NAME).map_err(|_| Refusal::BadId)?;

    let config = build.program_address(&[CONFIG_SEED], &REGISTRY)?;
    let organization = organization_address(build, args.name)?;
    let Some(views) = build.require_accounts(&[config, organization])? else { return Ok(()) };
    let [config_view, organization_view] = views else { return Err(Refusal::NoConfig.into()) };

    if organization_view.lamports() > 0 {
        return Err(Refusal::OrganizationExists.into());
    }

    let data = owned_data(config_view, RegistryConfigV1::DISCRIMINATOR).map_err(|_| Refusal::NoConfig)?;
    let fixed: &RegistryConfigV1 = account_fixed(&data).ok_or(Refusal::NoConfig)?;

    if fixed.organizations_gated.get() && fixed.admin != *creator {
        return Err(Refusal::OrganizationsGated.into());
    }

    let accounts = crate::accounts::CreateOrganization {
        payer: RENT_PAYER,
        creator: *creator,
        config,
        organization,
        system_program: anchor_lang::system_program::ID,
    };
    let args = CreateOrganizationArgs {
        name_hash: anchor_lang::sha256(args.name),
        name: args.name,
        authority: args.organization_authority,
    };

    push_instruction(build, &accounts, &crate::instruction::CreateOrganization { args }.data())
}
