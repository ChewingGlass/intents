//! `read_multisig_v1`: a multisig's members, their permissions, its threshold, its time lock, its
//! config authority, its next transaction index, and its first vault, for the `multisig.state` read
//! interface. It builds no instructions.

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::outputs;
use intents_builder::{Build, Column};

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

outputs! {
    /// The outputs of `multisig.state`. The vault is vault 0.
    struct StateOutputs<'a> {
        members: Column<'a, [u8; 33], &'a [u8; 32]>,
        permissions: Column<'a, [u8; 33], u8>,
        threshold: u16,
        time_lock: u32,
        config_authority: &'a [u8; 32],
        next_transaction_index: u64,
        vault: Address,
    }
}

fn read_multisig(build: &mut Build<'_>, multisig: &Loaded<Multisig>) -> core::result::Result<(), Stop> {
    let data = multisig.data()?;
    let settings = settings(&data)?;
    let next_index = settings.transaction_index.checked_add(1).ok_or(Refusal::BadAccount)?;
    let vault = first_vault(build, multisig.address())?;

    let outputs = StateOutputs {
        members: Column { rows: settings.members, item: |[key @ .., _]| key },
        permissions: Column { rows: settings.members, item: |[.., permissions]| *permissions },
        threshold: settings.threshold,
        time_lock: settings.time_lock,
        config_authority: settings.config_authority,
        next_transaction_index: next_index,
        vault,
    };

    Ok(build.outputs(&outputs)?)
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(StateOutputs::FIELDS, "chewing.glass/multisig.state");
    }
}
