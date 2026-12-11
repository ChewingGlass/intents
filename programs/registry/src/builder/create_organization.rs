//! `chewing.glass/sdp.registry.createOrganization`: a creator takes an organization's name and names
//! its authority. While the config gates organizations, only the admin creates one. The rent payer
//! pays for the account.
//!
//! The build reads no account. `create_organization` refuses a name that an organization holds, and
//! a creator that the gate refuses. It accepts an address that holds lamports but no account, so a
//! transfer to the address cannot block the name.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::{Build, RENT_PAYER};

use crate::builder::accounts::{organization_address, push_instruction, REGISTRY};
use crate::builder::refusal::{Refusal, Stop};
use crate::state::organization::{check_name, MAX_ORGANIZATION_NAME};
use crate::state::CONFIG_SEED;
use crate::{CreateOrganizationArgs, NewOrganizationV1};

pub fn create_organization(
    build: &mut Build<'_>,
    creator: &Address,
    change: &NewOrganizationV1<'_>,
) -> core::result::Result<(), Stop> {
    check_name(change.name, MAX_ORGANIZATION_NAME).map_err(|_| Refusal::BadId)?;

    let config = build.program_address(&[CONFIG_SEED], &REGISTRY)?;
    let organization = organization_address(build, change.name)?;

    let accounts = crate::accounts::CreateOrganization {
        payer: RENT_PAYER,
        creator: *creator,
        config,
        organization,
        system_program: anchor_lang::system_program::ID,
    };
    let args = CreateOrganizationArgs {
        name_hash: anchor_lang::sha256(change.name),
        name: change.name,
        authority: change.organization_authority,
    };

    push_instruction(build, &accounts, &crate::instruction::CreateOrganization { args }.data())
}
