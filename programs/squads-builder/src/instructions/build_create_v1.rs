//! A new multisig of `members`, each with every permission, no config authority and no time lock.
//! The creator pays the rent and signs as Squads' creator. The create key is a new account that
//! signs once and seeds the multisig's address. The multisig is the output.
//!
//! Squads charges the creator its program config's creation fee. The builder refuses a fee, so the
//! creator pays only rent, and the interface's "nothing else leaves" holds.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_builder::programs::SYSTEM;
use sdp_intents_builder::{Build, Meta};

use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{Reader, EXECUTE, INITIATE, SEED_PREFIX, SQUADS, VOTE};

/// `multisig_create_v2`.
pub const MULTISIG_CREATE_V2: [u8; 8] = [0x32, 0xdd, 0xc7, 0x5d, 0x28, 0xf5, 0x8b, 0xe9];
const PROGRAM_CONFIG_DISCRIMINATOR: [u8; 8] = [0xc4, 0xd2, 0x5a, 0xe7, 0x90, 0x95, 0x8c, 0x3f];
const SEED_MULTISIG: &[u8] = b"multisig";
const ALL_PERMISSIONS: u8 = INITIATE | VOTE | EXECUTE;
/// No config authority, then after the members no time lock, no rent collector and no memo.
const NO_CONFIG_AUTHORITY: u8 = 0;
const NO_TIME_LOCK: u32 = 0;
const NONE: u8 = 0;

/// The accounts of `chewing.glass/squads.v4.create`, in its order.
#[derive(Accounts)]
pub struct BuildCreateV1 {
    pub creator: UncheckedAccount,
    pub program_config: UncheckedAccount,
    pub create_key: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildCreateV1Args<'a> {
    pub members: Vec<[u8; 32]>,
    pub threshold: u16,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildCreateV1>, args: BuildCreateV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildCreateV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;

    finish(build_create(&mut build, &ctx.accounts, &args.members, args.threshold), build)
}

fn build_create(
    build: &mut Build<'_>,
    accounts: &BuildCreateV1,
    members: &[[u8; 32]],
    threshold: u16,
) -> core::result::Result<(), Stop> {
    let data = create_data(members, threshold)?;
    let treasury = {
        let config = accounts.program_config.account();
        if !config.owned_by(&SQUADS) {
            return Err(Refusal::NotSquads.into());
        }

        let config_data = config.try_borrow().map_err(|_| Refusal::BadAccount)?;
        free_treasury(&config_data)?
    };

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
    build.output(multisig.as_ref());

    Ok(())
}

/// The treasury of a program config that charges no creation fee. The config holds its authority,
/// the fee, then the treasury.
fn free_treasury(config: &[u8]) -> core::result::Result<Address, Refusal> {
    let mut reader = Reader::account(config, PROGRAM_CONFIG_DISCRIMINATOR)?;
    reader.address()?;

    if reader.u64()? != 0 {
        return Err(Refusal::CreationFee);
    }

    Ok(Address::new_from_array(*reader.address()?))
}

/// `MultisigCreateArgsV2` after the discriminator. Squads refuses an empty member list, a repeated
/// member and a threshold outside 1 to the member count. The builder refuses them first.
fn create_data(members: &[[u8; 32]], threshold: u16) -> core::result::Result<Vec<u8>, Refusal> {
    let count = u32::try_from(members.len()).map_err(|_| Refusal::BadMembers)?;
    let repeats =
        members.iter().enumerate().any(|(at, member)| members.get(..at).is_some_and(|before| before.contains(member)));
    let threshold_fits = threshold != 0 && usize::from(threshold) <= members.len();

    if repeats || !threshold_fits {
        return Err(Refusal::BadMembers);
    }

    let entries = members.iter().flat_map(|member| member.iter().copied().chain([ALL_PERMISSIONS]));

    Ok(MULTISIG_CREATE_V2
        .into_iter()
        .chain([NO_CONFIG_AUTHORITY])
        .chain(threshold.to_le_bytes())
        .chain(count.to_le_bytes())
        .chain(entries)
        .chain(NO_TIME_LOCK.to_le_bytes())
        .chain([NONE, NONE])
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_lists_each_member_with_every_permission() {
        let data = create_data(&[[1; 32], [2; 32]], 2);

        let expected: Vec<u8> = [
            &MULTISIG_CREATE_V2[..],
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
        let config = |fee: u64| [&PROGRAM_CONFIG_DISCRIMINATOR[..], &[3; 32], &fee.to_le_bytes(), &[9; 32]].concat();

        assert_eq!(free_treasury(&config(0)), Ok(Address::new_from_array([9; 32])));
        assert_eq!(free_treasury(&config(1)), Err(Refusal::CreationFee));
    }
}
