//! `read_multisig_v1`: a multisig's members, their permissions, its threshold, its time lock, its
//! config authority, its next transaction index, and its first vault, for the `multisig.state` read
//! interface. It builds no instructions.

use anchor_lang::prelude::*;
use intents_builder::{account, Build};
use pinocchio::account::AccountView;

use crate::refusal::{finish, Refusal, Stop};
use crate::squads::{Settings, SEED_PREFIX, SEED_VAULT, SQUADS};

#[derive(Accounts)]
pub struct ReadMultisigV1 {
    #[account(owner = SQUADS)]
    pub multisig: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadMultisigV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadMultisigV1>, args: ReadMultisigV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ReadMultisigV1 as TryAccounts>::HEADER_SIZE, remaining, args.bumps)?;
    let multisig = ctx.accounts.multisig.account();

    finish(read_multisig(&mut build, multisig), build)
}

/// The outputs in the interface's order: the members, their permissions, the threshold, the time
/// lock, the config authority, the next transaction index, and vault 0.
fn read_multisig(build: &mut Build<'_>, multisig: &AccountView) -> core::result::Result<(), Stop> {
    let data = account::data::<Settings>(multisig).ok_or(Refusal::NotSquads)?;
    let settings = Settings::read(&data)?;
    let next_index = settings.transaction_index.checked_add(1).ok_or(Refusal::BadAccount)?;
    let vault_seeds: [&[u8]; 4] = [SEED_PREFIX, multisig.address().as_ref(), SEED_VAULT, &[0]];
    let vault = build.program_address(&vault_seeds, &SQUADS)?;

    build.output_count(settings.members.len())?;
    settings.members.iter().for_each(|member| build.output(member.split_at(32).0));
    build.output_count(settings.members.len())?;
    settings.members.iter().for_each(|member| build.output(member.split_at(32).1));

    build.output(&settings.threshold.to_le_bytes());
    build.output(&settings.time_lock.to_le_bytes());
    build.output(settings.config_authority);
    build.output(&next_index.to_le_bytes());
    build.output(vault.as_ref());

    Ok(())
}
