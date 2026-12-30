//! The guard's accounts, and the registry scope that it reads. The config and the counter hold the
//! documents of `intents_spec::registry::guard` after an Anchor header, and the program reads them in
//! place. Only `configure` and its single-rule steps write a config, after its checks pass, so a
//! reader skips the checks. The counter's scheduled actions follow its document
//! (`intents_spec::registry::guard::schedule`).

use anchor_lang::prelude::*;
use intents_accounts::stored::TailAccount;
use intents_spec::registry::guard::schedule::Schedules;
use intents_spec::registry::guard::{GuardConfig, GuardCounter, GuardCounterDoc, GUARD_COUNTER_LEN};
use intents_spec::registry::scope::{GUARD_CONFIG_SEED, GUARD_COUNTER_SEED};
use intents_spec::wire::DocumentMut;
use intents_spec::{Address as SpecAddress, REGISTRY_PROGRAM};

use crate::error::GuardError;

mod counter;
mod registry_scope;

pub use counter::*;
pub use intents_spec::limits::{
    GUARD_MINT_RULES as MAX_MINTS, GUARD_TIMING_RULES as MAX_TIMINGS, GUARD_TRACKED as MAX_TRACKED,
};
pub use intents_spec::registry::guard::{
    DebtV1 as Debt, HoldingV1 as Holding, MintRuleV1 as MintRule, StampV1 as Stamp, TimingRuleV1 as TimingRule,
};
pub use registry_scope::*;

pub const REGISTRY: Address = Address::new_from_array(REGISTRY_PROGRAM.0);
/// The PDA `[EXECUTOR_SEED, crate::ID]` of the registry. It signs both hooks.
pub const EXECUTOR: Address = anchor_lang::address!("BwABKHKwuMKZnqagRGk7keWdHnkL62KJNKHWpwdVk162");
pub use intents_spec::limits::GUARD_MIN_SOL_CAP_LAMPORTS as MIN_SOL_CAP_LAMPORTS;

/// The Anchor header of a config. The tail holds a `GuardConfigDoc`.
#[account]
pub struct ConfigV2 {
    pub reserved: [u8; 8],
}

/// The Anchor header of a counter. The tail holds a `GuardCounterDoc`, then the scheduled actions.
#[account]
pub struct CounterV2 {
    pub reserved: [u8; 8],
}

pub type Config = TailAccount<ConfigV2>;
pub type Counter = TailAccount<CounterV2>;

/// The rules that a config holds.
pub fn config_rules(config: &Config) -> Result<GuardConfig<'_>> {
    GuardConfig::parse_stored(config.as_slice()).map_err(|_| GuardError::BadConfig.into())
}

pub fn counter_state(counter: &Counter) -> Result<GuardCounter<'_>> {
    let document = counter.as_slice().get(..GUARD_COUNTER_LEN).ok_or(GuardError::WrongVersion)?;

    GuardCounter::parse_stored(document).map_err(|_| GuardError::WrongVersion.into())
}

pub fn counter_schedules(counter: &Counter) -> Result<Schedules<'_>> {
    Ok(Schedules::new(counter.as_slice().get(GUARD_COUNTER_LEN..).ok_or(GuardError::WrongVersion)?))
}

/// A counter's document and its schedule bytes, borrowed apart.
pub struct CounterTail<'a> {
    pub document: DocumentMut<'a, GuardCounterDoc>,
    pub schedules: &'a mut [u8],
}

pub fn counter_tail(counter: &mut Counter) -> Result<CounterTail<'_>> {
    let (document, schedules) =
        counter.as_mut_slice().split_at_mut_checked(GUARD_COUNTER_LEN).ok_or(GuardError::WrongVersion)?;
    let document = DocumentMut::read(document).map_err(|_| GuardError::WrongVersion)?;

    Ok(CounterTail { document, schedules })
}

/// The scope that a config guards, for an accounts struct's constraint.
pub fn config_scope(config: &Config) -> Result<Address> {
    Ok(Address::new_from_array(config_rules(config)?.scope().0))
}

pub fn address(view: &AccountView) -> SpecAddress {
    SpecAddress(view.address().to_bytes())
}

pub fn config_address(scope: &Address) -> Address {
    Address::find_program_address(&[GUARD_CONFIG_SEED, scope.as_ref()], &crate::ID).0
}

pub fn counter_address(scope: &Address, wallet: &Address) -> Address {
    Address::find_program_address(&[GUARD_COUNTER_SEED, scope.as_ref(), wallet.as_ref()], &crate::ID).0
}

#[cfg(test)]
mod tests {
    extern crate std;

    use alloc::vec;
    use intents_spec::registry::guard::{GuardConfigDoc, MintMode, Unlisted};
    use intents_spec::registry::guard_hook::EXECUTOR_SEED;
    use intents_spec::wire::{Builder, Checked, PodU16, PodU32, PodU64, Reserved};

    use super::*;

    #[test]
    fn the_executor_is_the_registry_pda_of_this_guard() {
        let derived = Address::find_program_address(&[EXECUTOR_SEED, crate::ID.as_ref()], &REGISTRY);

        assert_eq!(derived, (EXECUTOR, 254));
    }

    /// The scope key of the solana.org interface `name` at `major`.
    fn solana_interface_key(name: &[u8], major: u16) -> [u8; 32] {
        let name_hash = anchor_lang::sha256(b"solana.org");
        let seeds: [&[u8]; 2] = [intents_spec::registry::ORGANIZATION_SEED, &name_hash];
        let publisher = Address::find_program_address(&seeds, &REGISTRY).0;
        let id = intents_spec::wire::DocumentIdV1 {
            publisher: SpecAddress(publisher.to_bytes()),
            name_hash: anchor_lang::sha256(name),
            version: intents_spec::wire::SemverV1 { major: PodU16::new(major), ..Default::default() },
        };

        crate::interface_key(&id)
    }

    /// The spec crate names the scope keys of `guard.schedule` and `scope.removeGuard` as constants,
    /// because a config's validation refuses a delay on each.
    #[test]
    fn the_undelayable_interface_keys_are_the_keys_of_their_interfaces() {
        use intents_spec::registry::guard::{
            REMOVE_GUARD_INTERFACE_KEY, SCHEDULE_INTERFACE_KEY, SCHEDULE_V2_INTERFACE_KEY,
        };

        assert_eq!(solana_interface_key(b"guard.schedule", 1), SCHEDULE_INTERFACE_KEY);
        assert_eq!(solana_interface_key(b"guard.schedule", 2), SCHEDULE_V2_INTERFACE_KEY);
        assert_eq!(solana_interface_key(b"scope.removeGuard", 1), REMOVE_GUARD_INTERFACE_KEY);

        let defence: [(&[u8], u16); 12] = [
            (b"guard.cancelSchedule".as_slice(), 1),
            (b"guard.cancelByVersion".as_slice(), 1),
            (b"scope.cancelChange".as_slice(), 1),
            (b"scope.setLock".as_slice(), 1),
            (b"scope.story.freeze".as_slice(), 1),
            (b"scope.story.allowLessOnly".as_slice(), 1),
            (b"scope.story.blockAction".as_slice(), 1),
            (b"scope.story.blockProvider".as_slice(), 1),
            (b"scope.story.sendToLabeled".as_slice(), 1),
            (b"scope.story.limitSend".as_slice(), 2),
            (b"scope.addGuard".as_slice(), 1),
            (b"guard.blockUnlistedTokens".as_slice(), 2),
        ];
        let keys = defence.map(|(name, major)| solana_interface_key(name, major));
        assert_eq!(keys, intents_spec::registry::guard::DEFENCE_INTERFACE_KEYS);
    }

    /// The registry calls the guard's schedule and cancels by the discriminators of the spec's ABI.
    #[test]
    fn the_guard_calls_of_the_registry_are_these_instructions() {
        use intents_spec::registry::guard_hook::{GUARD_CANCEL, GUARD_CANCEL_BY_VERSION, GUARD_SCHEDULE};

        assert_eq!(crate::instruction::Schedule::DISCRIMINATOR, GUARD_SCHEDULE);
        assert_eq!(crate::instruction::Cancel::DISCRIMINATOR, GUARD_CANCEL);
        assert_eq!(crate::instruction::CancelByVersion::DISCRIMINATOR, GUARD_CANCEL_BY_VERSION);
    }

    fn rule(mint: u8, window_seconds: u32, mode: MintMode, limit: u64) -> MintRule {
        MintRule {
            mint: SpecAddress([mint; 32]),
            window_seconds: PodU32::new(window_seconds),
            mode: Checked::new(mode),
            reserved: Reserved::ZERO,
            limit: PodU64::new(limit),
        }
    }

    /// The wallet page reads the config account by offsets. A change of this layout fails here until
    /// `fixtures/accounts/scope-guard-config.hex` is recorded again with
    /// `RECORD_ACCOUNT_FIXTURES=1 cargo test -p scope-guard --lib`. The wallet then fails until its
    /// offsets follow.
    #[test]
    fn the_config_account_matches_the_recorded_bytes() {
        let mints = [
            rule(0, 60, MintMode::Amount, 5_000_000_000),
            rule(2, 3600, MintMode::Amount, 1_500_000_000),
            rule(3, 86_400, MintMode::Percent, 2_500),
        ];
        let timings = [TimingRule { interface: [4; 32], delay: PodU32::new(60), cooldown: PodU32::new(30) }];
        let builder = Builder::<GuardConfigDoc> {
            version: intents_spec::registry::guard::GUARD_CONFIG_VERSION,
            unlisted: Checked::new(Unlisted::Refuse),
            scope: SpecAddress([1; 32]),
            generation: PodU64::new(7),
            mints: &mints,
            timings: &timings,
            pool: &[],
        };
        let mut document = vec![0; builder.head_len()];
        builder.write_head(&mut document).unwrap();
        assert!(GuardConfig::parse(&document).is_ok());

        let tail_len = u32::try_from(document.len()).unwrap().to_le_bytes();
        let bytes = [ConfigV2::DISCRIMINATOR, &[0; 8], &tail_len, &document].concat();
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/accounts/scope-guard-config.hex");

        if std::env::var_os("RECORD_ACCOUNT_FIXTURES").is_some() {
            std::fs::write(&path, format!("{hex}\n")).unwrap();
        }

        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), hex);
    }

    /// The wallet page reads the cooldown stamps and the scheduled actions of a counter by offsets. A
    /// change of this layout fails here until `fixtures/accounts/scope-guard-counter.hex` is recorded
    /// again with `RECORD_ACCOUNT_FIXTURES=1 cargo test -p scope-guard --lib`.
    #[test]
    fn the_counter_account_matches_the_recorded_bytes() {
        use bytemuck::Zeroable;
        use intents_spec::registry::guard::schedule::ScheduleHeadV1;
        use intents_spec::registry::guard::{CallPhase, GUARD_CONFIG_VERSION};

        let mut cooldowns = vec![Stamp::zeroed(); MAX_TIMINGS];
        cooldowns[0] = Stamp { key: [4; 32], at: PodU64::new(1_500) };
        let builder = Builder::<GuardCounterDoc> {
            version: GUARD_CONFIG_VERSION,
            phase: Checked::new(CallPhase::Idle),
            step_count: 0,
            scope: SpecAddress([1; 32]),
            wallet: SpecAddress([2; 32]),
            tracked_hash: [0; 32],
            slot: PodU64::new(9),
            holdings: &vec![Holding::zeroed(); MAX_TRACKED],
            debts: &vec![Debt::zeroed(); MAX_MINTS],
            cooldowns: &cooldowns,
            pool: &[],
        };
        let mut document = vec![0; builder.head_len()];
        builder.write_head(&mut document).unwrap();
        assert!(GuardCounter::parse(&document).is_ok());

        let actions = [[[5; 64].as_slice(), &[7, 7]].concat(), [[6; 64].as_slice(), &[8]].concat()];
        for (at, action) in [1_000, 2_000].into_iter().zip(&actions) {
            document.extend_from_slice(bytemuck::bytes_of(&ScheduleHeadV1::new(at, action).unwrap()));
            document.extend_from_slice(action);
        }

        let tail_len = u32::try_from(document.len()).unwrap().to_le_bytes();
        let bytes = [CounterV2::DISCRIMINATOR, &[0; 8], &tail_len, &document].concat();
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/accounts/scope-guard-counter.hex");

        if std::env::var_os("RECORD_ACCOUNT_FIXTURES").is_some() {
            std::fs::write(&path, format!("{hex}\n")).unwrap();
        }

        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), hex);
    }
}
