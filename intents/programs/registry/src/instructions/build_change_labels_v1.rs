//! `chewing.glass/sdp.registry.addLabels` and `removeLabels`: the authority of an organization changes
//! one of its labels lists. The list is the PDA of the organization and the hash of the list's name.
//! An add pays the rent of the entries that it adds with the rent payer, and a removal returns the
//! rent of the entries that it drops to the authority.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::{Build, RENT_PAYER};
use sdp_intents_spec::labels::LABELS_SEED;

use super::add_labels::ChangeLabelsArgs;
use super::build_approve_v1::BuildRegistryChangeV1;
use super::remove_labels::RemoveLabelsArgs;
use crate::builder::accounts::{organization_address, push_instruction, require_authority, Organization, REGISTRY};
use crate::builder::refusal::{finish, Refusal, Stop};

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildAddLabelsV1Args<'a> {
    pub organization: &'a [u8],
    pub list: &'a [u8],
    pub addresses: Vec<[u8; 32]>,
    pub labels: Vec<String>,
    pub kinds: Vec<String>,
    pub bumps: &'a [u8],
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildRemoveLabelsV1Args<'a> {
    pub organization: &'a [u8],
    pub list: &'a [u8],
    pub addresses: Vec<[u8; 32]>,
    pub bumps: &'a [u8],
}

pub fn build_add_labels_v1(ctx: &mut Context<BuildRegistryChangeV1>, args: BuildAddLabelsV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let header_size = <BuildRegistryChangeV1 as TryAccounts>::HEADER_SIZE;
    let mut build = Build::new(ctx.program_id, header_size, &remaining, args.bumps)?;

    finish(add_labels(&mut build, ctx.accounts.authority.address(), args), build)
}

pub fn build_remove_labels_v1(
    ctx: &mut Context<BuildRegistryChangeV1>,
    args: BuildRemoveLabelsV1Args<'_>,
) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let header_size = <BuildRegistryChangeV1 as TryAccounts>::HEADER_SIZE;
    let mut build = Build::new(ctx.program_id, header_size, &remaining, args.bumps)?;

    finish(remove_labels(&mut build, ctx.accounts.authority.address(), args), build)
}

/// The organization's list that `authority` may change.
struct OwnedList {
    organization: Address,
    labels: Address,
    name_hash: [u8; 32],
}

impl OwnedList {
    /// `None` until the builder reads the organization.
    fn find(
        build: &mut Build<'_>,
        authority: &Address,
        organization: &[u8],
        list: &[u8],
    ) -> core::result::Result<Option<Self>, Stop> {
        let organization = organization_address(build, organization)?;
        let Some(views) = build.require_accounts(&[organization])? else { return Ok(None) };

        let found = Organization::read(views.first().ok_or(Refusal::NoOrganization)?)?;
        require_authority(found.authority()? == *authority)?;

        let name_hash = anchor_lang::sha256(list);
        let labels = build.program_address(&[LABELS_SEED, organization.as_ref(), &name_hash], &REGISTRY)?;

        Ok(Some(Self { organization, labels, name_hash }))
    }
}

fn add_labels(
    build: &mut Build<'_>,
    authority: &Address,
    args: BuildAddLabelsV1Args<'_>,
) -> core::result::Result<(), Stop> {
    let count = args.addresses.len();

    if args.labels.len() != count || args.kinds.len() != count {
        return Err(Refusal::UnevenLabels.into());
    }

    let Some(list) = OwnedList::find(build, authority, args.organization, args.list)? else { return Ok(()) };
    let accounts = crate::accounts::AddLabels {
        payer: RENT_PAYER,
        authority: *authority,
        owner: list.organization,
        labels: list.labels,
        system_program: anchor_lang::system_program::ID,
    };
    let args = ChangeLabelsArgs {
        name_hash: list.name_hash,
        addresses: args.addresses,
        labels: args.labels,
        kinds: args.kinds,
    };

    push_instruction(build, &accounts, &crate::instruction::AddLabels { args }.data())
}

fn remove_labels(
    build: &mut Build<'_>,
    authority: &Address,
    args: BuildRemoveLabelsV1Args<'_>,
) -> core::result::Result<(), Stop> {
    let Some(list) = OwnedList::find(build, authority, args.organization, args.list)? else { return Ok(()) };
    let accounts = crate::accounts::RemoveLabels {
        recipient: *authority,
        authority: *authority,
        owner: list.organization,
        labels: list.labels,
    };
    let args = RemoveLabelsArgs { name_hash: list.name_hash, addresses: args.addresses };

    push_instruction(build, &accounts, &crate::instruction::RemoveLabels { args }.data())
}
