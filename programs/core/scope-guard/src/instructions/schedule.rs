use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_accounts::ProgramHasher;
use intents_spec::registry::guard_hook::step_digest;
use intents_spec::{Intent, Versioned};

use crate::clock::Now;
use crate::error::GuardError;
use crate::state::{counter_identity, counter_state_mut, Counter, MAX_SCHEDULE_WINDOW_SECONDS};

/// The wallet schedules the action that it states. The delay of the action's interface counts from
/// this time. The registry renders the stated action in the text that the owner signs, so a schedule
/// names an action, never a bare digest.
#[derive(Accounts)]
pub struct Schedule {
    #[account(address = counter_identity(&counter)?.wallet @ GuardError::WrongWallet)]
    pub wallet: Signer,
    #[account(address = counter_identity(&counter)?.scope @ GuardError::WrongScope)]
    pub scope: AddressOnly,
    #[account(mut)]
    pub counter: Counter,
}

/// A request without a window gets the longest one.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScheduleArgs {
    /// The stated action: the version accounts of its interface and implementation, then the intent
    /// (`intents_spec::Versioned`).
    pub action: Vec<u8>,
    pub window_seconds: Option<u32>,
}

impl ScheduleArgs {
    fn window_seconds(&self) -> u32 {
        self.window_seconds.unwrap_or(MAX_SCHEDULE_WINDOW_SECONDS)
    }

    /// The digest that `execute` claims for a step of the stated action that reads no earlier step.
    /// The intent must parse whole, so no other bytes can follow it in the hash.
    pub fn digest(&self) -> Result<[u8; 32]> {
        let stated = Versioned::parse(&self.action).map_err(|_| GuardError::BadSchedule)?;
        Intent::parse(stated.bytes).map_err(|_| GuardError::BadSchedule)?;

        Ok(step_digest::<ProgramHasher>(stated.bytes, &stated.versions, &[]))
    }

    pub fn check(&self) -> Result<()> {
        require!((1..=MAX_SCHEDULE_WINDOW_SECONDS).contains(&self.window_seconds()), GuardError::BadSchedule);

        Ok(())
    }
}

#[access_control(args.check())]
pub fn schedule(ctx: &mut Context<Schedule>, args: ScheduleArgs) -> Result<()> {
    let digest = args.digest()?;
    let now = Now::read()?.unix_seconds;
    let mut state = counter_state_mut(&mut ctx.accounts.counter)?;
    let mut parts = state.parts().map_err(|_| GuardError::WrongVersion)?;

    crate::state::schedule(&mut parts, digest, now, args.window_seconds())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use alloc::vec;
    use intents_spec::wire::{Builder, Reserved};
    use intents_spec::{IntentDoc, IntentVersions, Text};

    use super::*;

    /// A stated intent with no input, under version accounts of `seed`.
    pub(crate) fn stated(seed: u8) -> Vec<u8> {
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
    fn a_schedule_without_a_window_gets_the_longest_and_a_zero_window_is_refused() {
        let args = |window_seconds| ScheduleArgs { action: stated(1), window_seconds };

        assert_eq!(args(None).window_seconds(), MAX_SCHEDULE_WINDOW_SECONDS);
        assert!(args(None).check().is_ok());
        assert!(args(Some(0)).check().is_err());
        assert!(args(Some(MAX_SCHEDULE_WINDOW_SECONDS + 1)).check().is_err());
    }

    /// The digest is the hash of the stated value, which is what `execute` claims for its step.
    #[test]
    fn the_digest_is_the_hash_of_the_stated_action_and_nothing_else() {
        let action = stated(1);
        let digest = ScheduleArgs { action: action.clone(), window_seconds: None }.digest().unwrap();
        assert_eq!(digest, anchor_lang::solana_program::hash::hash(&action).to_bytes());

        let refused = |action: Vec<u8>| ScheduleArgs { action, window_seconds: None }.digest().is_err();
        assert!(refused([action.as_slice(), &[0]].concat()));
        assert!(refused(action[..64].to_vec()));
        assert!(refused(vec![0; 70]));
    }
}
