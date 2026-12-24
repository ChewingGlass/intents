//! `read_multisig_v1`: a multisig's members, their permissions, its threshold, its time lock, its
//! config authority, its next transaction index, and its first vault, for the `multisig.state` read
//! interface. It builds no instructions.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::Build;

use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{first_vault, settings, Multisig};

#[derive(Accounts)]
pub struct ReadMultisigV1 {
    pub multisig: Loaded<Multisig>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadMultisigV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadMultisigV1>, args: ReadMultisigV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(read_multisig(&mut build, &ctx.accounts.multisig), build)
}

/// The outputs of `multisig.state`. The vault is vault 0.
#[derive(AnchorSerialize)]
struct StateOutputs<'a> {
    members: Vec<&'a [u8; 32]>,
    permissions: Vec<u8>,
    threshold: u16,
    time_lock: u32,
    config_authority: &'a [u8; 32],
    next_transaction_index: u64,
    vault: Address,
}

fn read_multisig(build: &mut Build<'_>, multisig: &Loaded<Multisig>) -> core::result::Result<(), Stop> {
    let data = multisig.data()?;
    let settings = settings(&data)?;
    let next_index = settings.transaction_index.checked_add(1).ok_or(Refusal::BadAccount)?;
    let vault = first_vault(build, multisig.address())?;

    let (members, permissions) = settings
        .members
        .iter()
        .map(|member| {
            let [key @ .., permissions] = member;

            (key, *permissions)
        })
        .unzip();

    let outputs = StateOutputs {
        members,
        permissions,
        threshold: settings.threshold,
        time_lock: settings.time_lock,
        config_authority: settings.config_authority,
        next_transaction_index: next_index,
        vault,
    };

    Ok(build.outputs(&outputs)?)
}
