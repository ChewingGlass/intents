//! A new multisig of `members`, each with every permission, no config authority and no time lock.
//! The creator pays the rent and signs as Squads' creator. The create key is a new account that
//! signs once and seeds the multisig's address. The multisig is the output.
//!
//! Squads charges the creator its program config's creation fee. The builder refuses a fee, so the
//! creator pays only rent, and the interface's "nothing else leaves" holds.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded, ProgramAccount};
use intents_builder::outputs;
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};

use squads_builder_layout::program::{create_multisig_data, Member, ProgramConfig, PROGRAM_CONFIG_DISCRIMINATOR};

use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{fields, ALL_PERMISSIONS, SEED_MULTISIG, SEED_PREFIX, SQUADS};

/// Squads' program config.
pub struct SquadsProgramConfig;

impl ProgramAccount for SquadsProgramConfig {
    const OWNER: Address = SQUADS;
    const DISCRIMINATOR: &'static [u8] = &PROGRAM_CONFIG_DISCRIMINATOR;
}

/// The accounts of `chewing.glass/squads.v4.create`, in its order.
#[derive(Accounts)]
pub struct BuildCreateV1 {
    pub creator: AddressOnly,
    pub program_config: Loaded<SquadsProgramConfig>,
    pub create_key: AddressOnly,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildCreateV1Args<'a> {
    pub members: Vec<[u8; 32]>,
    pub threshold: u16,
    pub bumps: &'a [u8],
}

outputs! {
    /// The outputs of `multisig.create`.
    struct CreateOutputs {
        multisig: Address,
    }
}

pub(crate) fn handler(ctx: &mut Context<BuildCreateV1>, args: BuildCreateV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(build_create(&mut build, &ctx.accounts, &args.members, args.threshold), build)
}

fn build_create(
    build: &mut Build<'_>,
    accounts: &BuildCreateV1,
    members: &[[u8; 32]],
    threshold: u16,
) -> core::result::Result<(), Stop> {
    let data = create_data(members, threshold)?;
    let config = accounts.program_config.data()?;
    let treasury = free_treasury(fields(&config).rest())?;

    let create_key = accounts.create_key.address();
    let multisig = build.program_address(&[SEED_PREFIX, SEED_MULTISIG, create_key.as_ref()], &SQUADS)?;
    let metas = [
        Meta::readonly(accounts.program_config.address()),
        Meta::writable(&treasury),
        Meta::writable(&multisig),
        Meta::signer(create_key),
        Meta::writable_signer(accounts.creator.address()),
        Meta::readonly(&SYSTEM),
    ];

    build.instruction(&SQUADS, &metas, &data)?;

    Ok(build.outputs(&CreateOutputs { multisig })?)
}

/// The treasury of a program config that charges no creation fee.
fn free_treasury(fields: &[u8]) -> core::result::Result<Address, Refusal> {
    let config = ProgramConfig::read(fields)?;

    match config.creation_fee {
        0 => Ok(Address::new_from_array(*config.treasury)),
        _ => Err(Refusal::CreationFee),
    }
}

/// `MultisigCreateArgsV2` after the discriminator. Squads refuses an empty member list, a repeated
/// member and a threshold outside 1 to the member count. The builder refuses them first.
fn create_data(members: &[[u8; 32]], threshold: u16) -> core::result::Result<Vec<u8>, Refusal> {
    let repeats =
        members.iter().enumerate().any(|(at, member)| members.get(..at).is_some_and(|before| before.contains(member)));
    let threshold_fits = threshold != 0 && usize::from(threshold) <= members.len();

    if repeats || !threshold_fits {
        return Err(Refusal::BadMembers);
    }

    let members: Vec<Member> = members
        .iter()
        .map(|key| {
            let mut member = [ALL_PERMISSIONS; 33];
            let [member_key @ .., _] = &mut member;
            *member_key = *key;

            member
        })
        .collect();

    create_multisig_data(&members, threshold).ok_or(Refusal::BadMembers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_lists_each_member_with_every_permission() {
        let data = create_data(&[[1; 32], [2; 32]], 2);

        let expected: Vec<u8> = [
            &squads_builder_layout::program::MULTISIG_CREATE_V2[..],
            &[0],
            &2u16.to_le_bytes(),
            &2u32.to_le_bytes(),
            &[1; 32],
            &[7],
            &[2; 32],
            &[7],
            &0u32.to_le_bytes(),
            &[0, 0],
        ]
        .concat();
        assert_eq!(data, Ok(expected));
    }

    #[test]
    fn a_repeated_member_or_a_threshold_out_of_range_is_refused() {
        assert_eq!(create_data(&[[1; 32], [1; 32]], 1), Err(Refusal::BadMembers));
        assert_eq!(create_data(&[[1; 32]], 0), Err(Refusal::BadMembers));
        assert_eq!(create_data(&[[1; 32]], 2), Err(Refusal::BadMembers));
        assert_eq!(create_data(&[], 1), Err(Refusal::BadMembers));
    }

    #[test]
    fn a_creation_fee_is_refused() {
        let config = |fee: u64| [&[3; 32][..], &fee.to_le_bytes(), &[9; 32]].concat();

        assert_eq!(free_treasury(&config(0)), Ok(Address::new_from_array([9; 32])));
        assert_eq!(free_treasury(&config(1)), Err(Refusal::CreationFee));
    }
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(CreateOutputs::FIELDS, "chewing.glass/multisig.create");
    }
}
