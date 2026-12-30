use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_accounts::stored::insert;
use intents_spec::registry::guard::schedule::{Admission, ScheduleHeadV1};
use intents_spec::{Intent, Versioned};

use crate::clock::Now;
use crate::error::GuardError;
use crate::state::{counter_identity, counter_schedules, Counter, EXECUTOR};

/// The wallet schedules the action that it states, and the delay of the action's interface counts
/// from now. Only the registry's `guard_schedule` signs as the executor, with the stated action that
/// the registry renders in the text of the step. The rent payer funds the part of the new entry's
/// rent that the counter's spare rent does not cover.
#[derive(Accounts)]
pub struct Schedule {
    #[account(address = EXECUTOR)]
    pub executor: Signer,
    #[account(address = counter_identity(&counter)?.wallet @ GuardError::WrongWallet)]
    pub wallet: Signer,
    #[account(address = counter_identity(&counter)?.scope @ GuardError::WrongScope)]
    pub scope: AddressOnly,
    #[account(mut)]
    pub counter: Counter,
    #[account(mut)]
    pub rent_payer: Signer,
    pub system_program: Program<System>,
}

/// The stated action: the version accounts of its interface and implementation, then one whole
/// intent, so that no other bytes can follow the intent.
pub fn stated_action(action: &[u8]) -> Result<Versioned<'_>> {
    let stated = Versioned::parse(action).map_err(|_| GuardError::BadSchedule)?;
    Intent::parse(stated.bytes).map_err(|_| GuardError::BadSchedule)?;

    Ok(stated)
}

pub fn schedule(ctx: &mut Context<Schedule>, action: Vec<u8>) -> Result<()> {
    let stated = stated_action(&action)?;
    let admission = counter_schedules(&ctx.accounts.counter)?.admission(&stated);
    match admission.map_err(|_| GuardError::WrongVersion)? {
        Admission::Open => {}
        Admission::AlreadyScheduled => return Err(GuardError::AlreadyScheduled.into()),
        Admission::Full => return Err(GuardError::SchedulesFull.into()),
    }

    let head = ScheduleHeadV1::new(Now::read()?.unix_seconds, &action).map_err(|_| GuardError::BadSchedule)?;
    let entry = [bytemuck::bytes_of(&head), &action].concat();
    let end = ctx.accounts.counter.len();

    insert(&mut ctx.accounts.counter, end, &entry, &ctx.accounts.rent_payer)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use intents_spec::wire::{Builder, Reserved};
    use intents_spec::{IntentDoc, IntentVersions, Text};

    use super::*;

    /// A stated intent with no input, under version accounts of `seed`.
    fn stated(seed: u8) -> Vec<u8> {
        let inputs: &[Text] = &[];
        let builder = Builder::<IntentDoc> { flags: Reserved::ZERO, intent_inputs: inputs, pool: &[] };
        let intent = builder.build().unwrap();
        let versions = IntentVersions {
            interface: intents_spec::Address([seed; 32]),
            implementation: intents_spec::Address([seed.wrapping_add(1); 32]),
        };

        Versioned { versions, bytes: &intent }.to_vec()
    }

    #[test]
    fn a_stated_action_is_one_whole_intent_after_its_versions() {
        let action = stated(1);
        assert!(stated_action(&action).is_ok());

        assert!(stated_action(&[action.as_slice(), &[0]].concat()).is_err());
        assert!(stated_action(&action[..64]).is_err());
        assert!(stated_action(&[0; 70]).is_err());
    }
}
