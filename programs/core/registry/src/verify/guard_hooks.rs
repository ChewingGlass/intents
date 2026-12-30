//! The hooks of the principal's guards around the steps of `execute`
//! (`intents_spec::registry::guard_hook`). Each guard's executor PDA signs both of its hooks, so only
//! the registry writes a claim. The claim tracks each writable remaining account except the
//! principal and the counters. A CPI writes only an account that is writable in `execute`, so the
//! set holds every account that a step can change, and it is known before any build runs.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::{wincode, BORSH_CONFIG};
use bytemuck::{bytes_of, cast_slice, Zeroable};
use intents_builder::ProgramHasher;
use intents_spec::registry::guard_hook::{
    executor_seeds, GuardClaimHeadV3, GuardStepV3, EXECUTOR_SEED, GUARD_AFTER_V3, GUARD_BEFORE_V3, GUARD_CLAIM_VERSION,
};
use intents_spec::registry::scope::GuardTarget;
use intents_spec::wire::{PodU64, Reserved};
use intents_spec::{AccountRole, Address as SpecAddress, IntentVersions, NameHasher};
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::RegistryError;
use crate::instructions::{ExecuteArgs, GuardArgs, StepArgs};
use crate::state::spec_address;
use crate::verify::collect_sized;
use crate::verify::registry::StepVersions;
use crate::verify::scope::Governing;
use crate::verify::step::{step_accounts, Lookup};

/// The roles of the accounts before the tracked accounts: the executor PDA, the scope, the config,
/// the counter and the principal. The tracked and the tail accounts are readonly.
const HEAD_ROLES: [AccountRole; 5] = [
    AccountRole::ReadonlySigner,
    AccountRole::Readonly,
    AccountRole::Readonly,
    AccountRole::Writable,
    AccountRole::Readonly,
];

/// What the hooks read from the bundle.
pub struct HookedBundle<'b> {
    pub governing: &'b Governing,
    pub guards: &'b [GuardTarget],
    pub principal: AccountView,
    pub args: &'b ExecuteArgs<'b>,
    pub lookup: &'b Lookup<'b>,
}

/// The guards of a bundle, checked against the governing scope, with the claim that each hook
/// sends. It holds no borrow, so each hook can pass any account.
pub struct GuardHooks {
    guards: Vec<HookedGuard>,
    accounts: HookAccounts,
    claim: Claim,
}

/// The accounts that each hook passes besides those of its guard.
struct HookAccounts {
    scope: AccountView,
    principal: AccountView,
    tracked: Vec<AccountView>,
}

struct HookedGuard {
    program: AccountView,
    config: AccountView,
    counter: AccountView,
    executor: AccountView,
    executor_bump: u8,
    tail: Vec<AccountView>,
}

/// The hook data that every guard shares. The head's `tail_count` is zero here. `before` is the
/// whole before data, and each hook writes its guard's `tail_count` into it.
struct Claim {
    head: GuardClaimHeadV3,
    before: Vec<u8>,
}

/// Where the head sits in the hook data, after the discriminator.
const HEAD: core::ops::Range<usize> = GUARD_BEFORE_V3.len()..GUARD_BEFORE_V3.len() + size_of::<GuardClaimHeadV3>();

impl GuardHooks {
    /// One entry of `args.guards` for each guard of the scope, in scope order. The step documents
    /// load once here for the claim, and each step loads them again when it runs.
    pub fn check(bundle: HookedBundle<'_>) -> Result<Self> {
        let HookedBundle { governing, guards, principal, args, lookup } = bundle;
        require!(args.guards.len() == guards.len(), RegistryError::WrongGuardAccounts);

        let guards = guards.iter().zip(&args.guards).map(|(target, entry)| HookedGuard::check(target, entry, lookup));
        let guards = collect_sized(guards)?;
        let counters: Vec<&AccountView> = guards.iter().map(|guard| &guard.counter).collect();
        let tracked = tracked(lookup.remaining, &principal, &counters);
        let claim = Claim::of(args, lookup, ClaimSubject { governing, principal: &principal, tracked: &tracked })?;
        let accounts = HookAccounts { scope: governing.view(), principal, tracked };

        Ok(Self { guards, accounts, claim })
    }

    /// The executor PDAs, which no built instruction may name.
    pub fn executors(&self) -> impl Iterator<Item = SpecAddress> + '_ {
        self.guards.iter().map(|guard| spec_address(guard.executor.address()))
    }

    pub fn before(&mut self) -> Result<()> {
        let Self { guards, accounts, claim } = self;

        guards.iter().try_for_each(|guard| accounts.invoke(guard, claim.before(tail_count(guard)?)?))
    }

    pub fn after(&self) -> Result<()> {
        self.guards.iter().try_for_each(|guard| self.accounts.invoke(guard, &self.claim.after(tail_count(guard)?)?))
    }
}

impl HookAccounts {
    fn invoke(&self, guard: &HookedGuard, data: &[u8]) -> Result<()> {
        let head = [&guard.executor, &self.scope, &guard.config, &guard.counter, &self.principal];
        let views: Vec<&AccountView> = head.into_iter().chain(&self.tracked).chain(&guard.tail).collect();
        let roles = HEAD_ROLES.into_iter().chain(core::iter::repeat(AccountRole::Readonly));
        let metas: Vec<InstructionAccount<'_>> = views
            .iter()
            .zip(roles)
            .map(|(view, role)| InstructionAccount::new(view.address(), role.writable(), role.signer()))
            .collect();
        let instruction = InstructionView { program_id: guard.program.address(), data, accounts: &metas };

        let bump = [guard.executor_bump];
        let seeds = [Seed::from(EXECUTOR_SEED), Seed::from(guard.program.address().as_ref()), Seed::from(&bump)];

        invoke_signed_with_slice(&instruction, &views, &[Signer::from(&seeds)])
    }
}

impl HookedGuard {
    /// The guard's program, config and executor PDA must be among the accounts, and the guard
    /// program must own the counter, which is writable.
    fn check(target: &GuardTarget, entry: &GuardArgs<'_>, lookup: &Lookup<'_>) -> Result<Self> {
        let find = |address: &SpecAddress| lookup.view(address).ok_or(RegistryError::WrongGuardAccounts);
        let program = find(&target.program)?;
        let config = find(&target.config)?;
        let counter = entry.counter.of(lookup.remaining).copied().ok_or(RegistryError::WrongGuardAccounts)?;
        #[allow(clippy::disallowed_methods, reason = "the counter is a remaining account")]
        // allow-account-check: the scope names the guard program that owns the counter
        let guard_writes = counter.is_writable() && counter.owned_by(program.address());
        require!(guard_writes, RegistryError::WrongGuardAccounts);

        let executor = find(&target.executor)?;
        let tail = step_accounts(lookup.remaining, entry.tail).map_err(|_| RegistryError::WrongGuardAccounts)?;

        Ok(Self { program, config, counter, executor, executor_bump: target.executor_bump, tail })
    }
}

/// The scope's record of the guard `program` with `config`, and the executor PDA that signs its
/// hooks. Only the registry writes a scope, so `execute` reads the executor from the record.
pub fn guard_target(program: &Address, config: &Address) -> Result<GuardTarget> {
    let program = spec_address(program);
    let executor = intents_engine::find_program_address_and_bump(&executor_seeds(&program), &spec_address(&crate::ID))
        .ok_or(RegistryError::InvalidScope)?;

    Ok(GuardTarget {
        program,
        config: spec_address(config),
        executor: executor.address,
        executor_bump: executor.bump,
        reserved: Reserved::ZERO,
    })
}

/// Each writable remaining account once, in position order, except the principal and the counters.
#[allow(clippy::disallowed_methods, reason = "the hook tracks each account that the call can change")]
fn tracked(remaining: &[AccountView], principal: &AccountView, counters: &[&AccountView]) -> Vec<AccountView> {
    let excluded = |view: &AccountView| {
        view.address() == principal.address() || counters.iter().any(|counter| counter.address() == view.address())
    };

    remaining.iter().filter(|view| view.is_writable() && !excluded(view)).fold(Vec::new(), |mut tracked, view| {
        if !tracked.iter().any(|seen: &AccountView| seen.address() == view.address()) {
            tracked.push(*view);
        }

        tracked
    })
}

/// What a claim names besides the steps.
struct ClaimSubject<'c> {
    governing: &'c Governing,
    principal: &'c AccountView,
    tracked: &'c [AccountView],
}

impl Claim {
    fn of(args: &ExecuteArgs<'_>, lookup: &Lookup<'_>, subject: ClaimSubject<'_>) -> Result<Self> {
        let steps = collect_sized(args.steps.iter().map(|step| step_claim(step, lookup)))?;
        let tracked: Vec<&[u8]> = subject.tracked.iter().map(|view| view.address().as_ref()).collect();
        let inputs = ClaimInputs {
            steps: &steps,
            step_args: &args.steps,
            tracked: &tracked,
            relay_fee: args.relay_fee.unwrap_or(0),
            principal: spec_address(subject.principal.address()),
            scope: subject.governing.address(),
        };

        Self::new(&inputs)
    }

    /// The bundle hash covers the step args in the before data, so the data is written first and
    /// the head is written into it last.
    fn new(inputs: &ClaimInputs<'_>) -> Result<Self> {
        let mut before = before_data(inputs.steps, inputs.step_args)?;
        let step_args_start = HEAD.end.checked_add(size_of_val(inputs.steps));
        let step_args =
            step_args_start.and_then(|start| before.get(start..)).ok_or(RegistryError::WrongStepAccounts)?;

        let count = |len: usize| u8::try_from(len).map_err(|_| RegistryError::WrongGuardAccounts);
        let head = GuardClaimHeadV3 {
            version: GUARD_CLAIM_VERSION,
            step_count: count(inputs.steps.len())?,
            tracked_count: count(inputs.tracked.len())?,
            tail_count: 0,
            reserved: Reserved::ZERO,
            relay_fee: PodU64::new(inputs.relay_fee),
            principal: inputs.principal,
            scope: inputs.scope,
            bundle_hash: anchor_lang::sha256(step_args),
            tracked_hash: ProgramHasher::sha256(inputs.tracked),
        };
        before.get_mut(HEAD).ok_or(RegistryError::WrongStepAccounts)?.copy_from_slice(bytes_of(&head));

        Ok(Self { head, before })
    }

    fn before(&mut self, tail_count: u8) -> Result<&[u8]> {
        let head = self.before.get_mut(HEAD).and_then(|head| bytemuck::try_from_bytes_mut(head).ok());
        let head: &mut GuardClaimHeadV3 = head.ok_or(RegistryError::WrongGuardAccounts)?;
        head.tail_count = tail_count;

        Ok(&self.before)
    }

    fn after(&self, tail_count: u8) -> Result<[u8; HEAD.end]> {
        let head = GuardClaimHeadV3 { tail_count, ..self.head };
        let mut data = [0; HEAD.end];
        let (discriminator, rest) = data.split_first_chunk_mut().ok_or(RegistryError::WrongGuardAccounts)?;
        *discriminator = GUARD_AFTER_V3;
        rest.copy_from_slice(bytes_of(&head));

        Ok(data)
    }
}

/// What a claim holds, read from the bundle.
struct ClaimInputs<'c> {
    steps: &'c [GuardStepV3],
    step_args: &'c [StepArgs<'c>],
    /// The address of each tracked account.
    tracked: &'c [&'c [u8]],
    relay_fee: u64,
    principal: SpecAddress,
    scope: SpecAddress,
}

fn tail_count(guard: &HookedGuard) -> Result<u8> {
    Ok(u8::try_from(guard.tail.len()).map_err(|_| RegistryError::WrongGuardAccounts)?)
}

/// The before data with a zero head: the discriminator, the head, the steps, then the borsh
/// `StepArgs` of each step after its `u16` length.
fn before_data(steps: &[GuardStepV3], step_args: &[StepArgs<'_>]) -> Result<Vec<u8>> {
    let encoded_len = |step: &StepArgs<'_>| {
        let len = wincode::config::serialized_size(step, BORSH_CONFIG).ok().and_then(|len| u16::try_from(len).ok());

        len.ok_or(RegistryError::WrongStepAccounts)
    };
    let len = step_args.iter().try_fold(HEAD.end.saturating_add(size_of_val(steps)), |len, step| {
        Ok::<_, anchor_lang::Error>(
            len.saturating_add(size_of::<u16>()).saturating_add(usize::from(encoded_len(step)?)),
        )
    })?;

    let mut data = Vec::with_capacity(len);
    data.extend_from_slice(&GUARD_BEFORE_V3);
    data.extend_from_slice(bytes_of(&GuardClaimHeadV3::zeroed()));
    data.extend_from_slice(cast_slice(steps));
    step_args.iter().try_for_each(|step| -> Result<()> {
        data.extend_from_slice(&encoded_len(step)?.to_le_bytes());

        Ok(wincode::config::serialize_into(&mut data, step, BORSH_CONFIG)
            .map_err(|_| RegistryError::WrongStepAccounts)?)
    })?;

    Ok(data)
}

/// The version accounts of the step's two documents, and the ids that they hold.
fn step_claim(step: &StepArgs<'_>, lookup: &Lookup<'_>) -> Result<GuardStepV3> {
    let document_positions = step.accounts.first_chunk::<4>().ok_or(RegistryError::WrongStepAccounts)?;
    let [Some(interface_index), Some(implementation_index), Some(interface), Some(implementation)] =
        document_positions.map(|position| lookup.remaining.get(usize::from(position)))
    else {
        return Err(RegistryError::WrongStepAccounts.into());
    };
    let versions = IntentVersions {
        interface: spec_address(interface.address()),
        implementation: spec_address(implementation.address()),
    };
    let loaded = StepVersions::load([interface_index, implementation_index, interface, implementation])?;
    let [interface, implementation] = loaded.ids()?;

    Ok(GuardStepV3 { versions, interface, implementation })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two steps in borsh, the second with a chained input.
    fn step_bytes() -> [Vec<u8>; 2] {
        let field = |bytes: &[u8]| [&u32::try_from(bytes.len()).unwrap().to_le_bytes()[..], bytes].concat();
        let step = |intent: &[u8], chained: &[u8]| {
            [
                field(intent),
                field(&[9; 64]),
                field(&[1, 2]),
                5_000u64.to_le_bytes().to_vec(),
                field(&[0, 1, 2, 3, 4]),
                vec![1],
                field(&[]),
                field(&[]),
                vec![0],
                chained.to_vec(),
            ]
            .concat()
        };

        [step(&[7; 40], &[0]), step(&[8; 41], &[1, 1, 0, 0, 0, 2, 0, 0])]
    }

    /// The claim as `Claim::of` wrote it before it wrote the head into one buffer: each step encoded
    /// alone and appended, and the hook data built by `concat`.
    fn reference(inputs: &ClaimInputs<'_>, tail_count: u8) -> [Vec<u8>; 2] {
        let step_args: Vec<u8> = inputs
            .step_args
            .iter()
            .flat_map(|step| {
                let encoded = wincode::config::serialize(step, BORSH_CONFIG).unwrap();
                [&u16::try_from(encoded.len()).unwrap().to_le_bytes()[..], &encoded].concat()
            })
            .collect();
        let addresses: Vec<u8> = inputs.tracked.concat();
        let head = GuardClaimHeadV3 {
            version: GUARD_CLAIM_VERSION,
            step_count: u8::try_from(inputs.steps.len()).unwrap(),
            tracked_count: u8::try_from(inputs.tracked.len()).unwrap(),
            tail_count,
            reserved: Reserved::ZERO,
            relay_fee: PodU64::new(inputs.relay_fee),
            principal: inputs.principal,
            scope: inputs.scope,
            bundle_hash: anchor_lang::sha256(&step_args),
            tracked_hash: anchor_lang::sha256(&addresses),
        };

        [
            [&GUARD_BEFORE_V3[..], bytes_of(&head), cast_slice(inputs.steps), &step_args].concat(),
            [&GUARD_AFTER_V3[..], bytes_of(&head)].concat(),
        ]
    }

    #[test]
    fn the_claim_is_the_encoded_steps_with_their_hashes() {
        let bytes = step_bytes();
        let step_args: Vec<StepArgs<'_>> =
            bytes.iter().map(|bytes| wincode::config::deserialize_exact(bytes, BORSH_CONFIG).unwrap()).collect();
        let steps = [1u8, 2].map(|fill| bytemuck::cast::<[u8; 204], GuardStepV3>([fill; 204]));
        let addresses = [[3u8; 32], [4; 32], [5; 32]];
        let tracked: Vec<&[u8]> = addresses.iter().map(|address| &address[..]).collect();
        let inputs = ClaimInputs {
            steps: &steps,
            step_args: &step_args,
            tracked: &tracked,
            relay_fee: 77,
            principal: SpecAddress([6; 32]),
            scope: SpecAddress([7; 32]),
        };
        let mut claim = Claim::new(&inputs).unwrap();

        for tail_count in [2, 0] {
            let [before, after] = reference(&inputs, tail_count);
            assert_eq!(claim.before(tail_count).unwrap(), before);
            assert_eq!(claim.after(tail_count).unwrap(), &after[..]);
        }

        let (_, step_args) = claim.before.split_at(HEAD.end + 2 * 204);
        let received: Vec<u8> = bytes
            .iter()
            .flat_map(|bytes| [&u16::try_from(bytes.len()).unwrap().to_le_bytes()[..], bytes].concat())
            .collect();
        assert_eq!(step_args, received);
        assert_eq!(
            [claim.head.bundle_hash, claim.head.tracked_hash].map(hex),
            [
                "1edaa265e5625db6e12a4c777d8c1fd8c17d2c4daca286a7739a9789a0ce8d75",
                "6009f5811453c05262122ffbe94a7cda19c1f05e61753f378d183b1525e370ae",
            ]
        );
    }

    fn hex(bytes: [u8; 32]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}
