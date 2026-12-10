//! `chewing.glass/sdp.registry.addLabels` and `removeLabels`: the authority of an organization changes
//! one of its labels lists. The list is the PDA of the organization and the hash of the list's name.
//! An add pays the rent of the entries that it adds with the rent payer, and a removal returns the
//! rent of the entries that it drops to the authority.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_builder::{Build, RENT_PAYER};
use sdp_intents_spec::labels::{check_label_for_address, label_taken, Labels, LABELS_SEED};
use sdp_intents_spec::Address as SpecAddress;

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
    fn derive(build: &mut Build<'_>, organization: &[u8], list: &[u8]) -> core::result::Result<Self, Stop> {
        let organization = organization_address(build, organization)?;
        let name_hash = anchor_lang::sha256(list);
        let labels = build.program_address(&[LABELS_SEED, organization.as_ref(), &name_hash], &REGISTRY)?;

        Ok(Self { organization, labels, name_hash })
    }

    /// `None` until the builder reads the organization.
    fn find(
        build: &mut Build<'_>,
        authority: &Address,
        organization: &[u8],
        list: &[u8],
    ) -> core::result::Result<Option<Self>, Stop> {
        let owned = Self::derive(build, organization, list)?;
        let Some(views) = build.require_accounts(&[owned.organization])? else { return Ok(None) };
        owned.require_authority(views.first(), authority)?;

        Ok(Some(owned))
    }

    fn require_authority(
        &self,
        organization: Option<&AccountView>,
        authority: &Address,
    ) -> core::result::Result<(), Stop> {
        let found = Organization::read(organization.ok_or(Refusal::NoOrganization)?)?;

        require_authority(found.authority()? == *authority)
    }
}

/// Refuses an add that the registry would refuse with `BadLabel`, such as `my vault` for an address
/// other than the organization.
fn refuse_bad_labels(organization: &Address, args: &BuildAddLabelsV1Args<'_>) -> core::result::Result<(), Stop> {
    let owner = SpecAddress(organization.to_bytes());
    let mut labeled = args.addresses.iter().map(|address| SpecAddress(*address)).zip(&args.labels);

    match labeled.all(|(address, label)| check_label_for_address(&address, label, Some(&owner)).is_ok()) {
        true => Ok(()),
        false => Err(Refusal::BadLabel.into()),
    }
}

/// Refuses an add that the registry would refuse with `LabelTaken`, in the order that the registry
/// adds the entries. A list that does not exist yet holds no label.
fn refuse_taken_labels(list: &AccountView, args: &BuildAddLabelsV1Args<'_>) -> core::result::Result<(), Stop> {
    if !list.owned_by(&REGISTRY) {
        return Ok(());
    }

    let data = list.try_borrow().map_err(|_| Refusal::NotAList)?;
    let labels = Labels::parse(&data).map_err(|_| Refusal::NotAList)?;
    let mut held: Vec<(SpecAddress, &str)> =
        labels.entries.iter().filter_map(|entry| Some((entry.address, entry.label().ok()?))).collect();

    for (address, label) in args.addresses.iter().map(|address| SpecAddress(*address)).zip(&args.labels) {
        if label_taken(held.iter().copied(), &address, label) {
            return Err(Refusal::LabelTaken.into());
        }

        held.retain(|(holder, _)| *holder != address);
        held.push((address, label));
    }

    Ok(())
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

    let list = OwnedList::derive(build, args.organization, args.list)?;
    refuse_bad_labels(&list.organization, &args)?;
    let Some(views) = build.require_accounts(&[list.organization, list.labels])? else { return Ok(()) };
    list.require_authority(views.first(), authority)?;
    refuse_taken_labels(views.get(1).ok_or(Refusal::NotAList)?, &args)?;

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
