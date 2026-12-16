//! `chewing.glass/intents.registry.addLabels` and `removeLabels`: the authority of an organization
//! changes one of its labels lists. The list is the PDA of the organization and the hash of the
//! list's name. An add pays the rent of the entries that it adds with the rent payer, and a removal
//! returns the rent of the entries that it drops to the authority.
//!
//! The build reads no account. `add_labels` and `remove_labels` check the authority, the lengths
//! of the lists, and each label.

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use intents_builder::{Build, RENT_PAYER};
use intents_spec::registry::labels::LABELS_SEED;

use crate::builder::accounts::{organization_address, push_instruction, REGISTRY};
use crate::builder::refusal::Stop;
use crate::instructions::add_labels::ChangeLabelsArgs;
use crate::instructions::remove_labels::RemoveLabelsArgs;
use crate::{LabelsAdditionV1, LabelsRemovalV1};

/// An organization's list.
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
}

pub fn add_labels(
    build: &mut Build<'_>,
    authority: &Address,
    change: &LabelsAdditionV1<'_>,
) -> core::result::Result<(), Stop> {
    let list = OwnedList::derive(build, change.organization, change.list)?;
    let accounts = crate::accounts::AddLabels {
        payer: RENT_PAYER,
        authority: *authority,
        owner: list.organization,
        labels: list.labels,
        system_program: anchor_lang::system_program::ID,
    };
    let args = ChangeLabelsArgs {
        name_hash: list.name_hash,
        addresses: change.addresses.clone(),
        labels: change.labels.clone(),
        kinds: change.kinds.clone(),
    };

    push_instruction(build, &accounts, &crate::instruction::AddLabels { args }.data())
}

pub fn remove_labels(
    build: &mut Build<'_>,
    authority: &Address,
    change: &LabelsRemovalV1<'_>,
) -> core::result::Result<(), Stop> {
    let list = OwnedList::derive(build, change.organization, change.list)?;
    let accounts = crate::accounts::RemoveLabels {
        recipient: *authority,
        authority: *authority,
        owner: list.organization,
        labels: list.labels,
    };
    let args = RemoveLabelsArgs { name_hash: list.name_hash, addresses: change.addresses.clone() };

    push_instruction(build, &accounts, &crate::instruction::RemoveLabels { args }.data())
}
