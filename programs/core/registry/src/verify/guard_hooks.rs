//! The hooks of the principal's guards around the steps of `execute`
//! (`intents_spec::registry::guard_hook`). Each guard's executor PDA signs both of its hooks, so only
//! the registry writes a claim. The claim tracks each writable remaining account except the
//! principal and the counters. A CPI writes only an account that is writable in `execute`, so the
//! set holds every account that a step can change, and it is known before any build runs.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::{wincode, BORSH_CONFIG};
use bytemuck::{bytes_of, cast_slice};
use intents_spec::registry::guard_hook::{
    executor_seeds, GuardClaimHeadV2, GuardStepV2, EXECUTOR_SEED, GUARD_AFTER_V2, GUARD_BEFORE_V2, GUARD_CLAIM_VERSION,
};
use intents_spec::registry::scope::GuardTarget;
use intents_spec::wire::{DocumentIdV1, PodU64, Reserved};
use intents_spec::{AccountRole, Address as SpecAddress};
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::RegistryError;
use crate::instructions::{ExecuteArgs, GuardArgs, StepArgs};
use crate::state::spec_address;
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
    scope: AccountView,
    principal: AccountView,
    tracked: Vec<AccountView>,
    claim: Claim,
}

struct HookedGuard {
    program: AccountView,
    config: AccountView,
    counter: AccountView,
    executor: AccountView,
    executor_bump: u8,
    tail: Vec<AccountView>,
}

/// The parts of the hook data that every guard shares. The head's `tail_count` is zero here.
struct Claim {
    head: GuardClaimHeadV2,
    steps: Vec<GuardStepV2>,
    step_args: Vec<u8>,
}

impl GuardHooks {
    /// One entry of `args.guards` for each guard of the scope, in scope order. The step documents
    /// load once here for the claim, and each step loads them again when it runs.
    pub fn check(bundle: HookedBundle<'_>) -> Result<Self> {
        let HookedBundle { governing, guards, principal, args, lookup } = bundle;
        require!(args.guards.len() == guards.len(), RegistryError::WrongGuardAccounts);

        let guards = guards
            .iter()
            .zip(&args.guards)
            .map(|(target, entry)| HookedGuard::check(target, entry, lookup))
            .collect::<Result<Vec<_>>>()?;
        let counters: Vec<&AccountView> = guards.iter().map(|guard| &guard.counter).collect();
        let tracked = tracked(lookup.remaining, &principal, &counters);
        let claim = Claim::of(args, lookup, ClaimSubject { governing, principal: &principal, tracked: &tracked })?;

        Ok(Self { guards, scope: governing.view(), principal, tracked, claim })
    }

    /// The executor PDAs, which no built instruction may name.
    pub fn executors(&self) -> impl Iterator<Item = SpecAddress> + '_ {
        self.guards.iter().map(|guard| spec_address(guard.executor.address()))
    }

    pub fn before(&self) -> Result<()> {
        self.guards.iter().try_for_each(|guard| self.invoke(guard, &self.claim.before(guard)?))
    }

    pub fn after(&self) -> Result<()> {
        self.guards.iter().try_for_each(|guard| self.invoke(guard, &self.claim.after(guard)?))
    }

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
        let steps = args.steps.iter().try_fold(Vec::new(), |mut claims, step| {
            let claim = step_claim(step, &claims, lookup)?;
            claims.push(claim);

            Ok::<_, anchor_lang::Error>(claims)
        })?;
        let step_args = args.steps.iter().try_fold(Vec::new(), |mut bytes, step| {
            let encoded =
                wincode::config::serialize(step, BORSH_CONFIG).map_err(|_| RegistryError::WrongStepAccounts)?;
            let len = u16::try_from(encoded.len()).map_err(|_| RegistryError::WrongStepAccounts)?;
            bytes.extend_from_slice(&len.to_le_bytes());
            bytes.extend_from_slice(&encoded);

            Ok::<_, anchor_lang::Error>(bytes)
        })?;

        let addresses: Vec<u8> = subject.tracked.iter().flat_map(|view| view.address().to_bytes()).collect();
        let count = |len: usize| u8::try_from(len).map_err(|_| RegistryError::WrongGuardAccounts);
        let head = GuardClaimHeadV2 {
            version: GUARD_CLAIM_VERSION,
            step_count: count(steps.len())?,
            tracked_count: count(subject.tracked.len())?,
            tail_count: 0,
            reserved: Reserved::ZERO,
            relay_fee: PodU64::new(args.relay_fee.unwrap_or(0)),
            principal: spec_address(subject.principal.address()),
            scope: subject.governing.address(),
            bundle_hash: anchor_lang::sha256(&step_args),
            tracked_hash: anchor_lang::sha256(&addresses),
        };

        Ok(Self { head, steps, step_args })
    }

    fn head(&self, guard: &HookedGuard) -> Result<GuardClaimHeadV2> {
        let tail_count = u8::try_from(guard.tail.len()).map_err(|_| RegistryError::WrongGuardAccounts)?;

        Ok(GuardClaimHeadV2 { tail_count, ..self.head })
    }

    fn before(&self, guard: &HookedGuard) -> Result<Vec<u8>> {
        let head = self.head(guard)?;

        Ok([&GUARD_BEFORE_V2[..], bytes_of(&head), cast_slice(&self.steps), &self.step_args].concat())
    }

    fn after(&self, guard: &HookedGuard) -> Result<Vec<u8>> {
        Ok([&GUARD_AFTER_V2[..], bytes_of(&self.head(guard)?)].concat())
    }
}

/// The digest of the step's intent and the ids of its two documents.
fn step_claim(step: &StepArgs<'_>, earlier: &[GuardStepV2], lookup: &Lookup<'_>) -> Result<GuardStepV2> {
    let document_positions = step.accounts.first_chunk::<4>().ok_or(RegistryError::WrongStepAccounts)?;
    let [Some(interface_index), Some(implementation_index), Some(interface), Some(implementation)] =
        document_positions.map(|position| lookup.remaining.get(usize::from(position)))
    else {
        return Err(RegistryError::WrongStepAccounts.into());
    };
    let versions = StepVersions::load([interface_index, implementation_index, interface, implementation])?;
    let documents = versions.ids()?;
    let [interface, implementation] = documents;

    Ok(GuardStepV2 { digest: step_digest(step, &documents, earlier)?, interface, implementation })
}

/// The digest that a delay schedules: the hash of the intent, the ids of its interface and
/// implementation, then each input that reads a measured output, with the output and the digest of
/// its step. So the delay covers the documents that run the intent and where the amount comes from.
/// The header of the intent holds its length, so the ids cannot be read as part of the intent.
fn step_digest(step: &StepArgs<'_>, documents: &[DocumentIdV1; 2], earlier: &[GuardStepV2]) -> Result<[u8; 32]> {
    let sources = step.chained.into_iter().flatten().try_fold(Vec::new(), |mut sources, reference| {
        let source = earlier.get(reference.step()).ok_or(RegistryError::ChainSourceMissing)?;
        sources.extend_from_slice(&[reference.input().into(), reference.output().into()]);
        sources.extend_from_slice(&source.digest);

        Ok::<_, anchor_lang::Error>(sources)
    })?;

    Ok(anchor_lang::sha256(&[step.intent, bytes_of(documents), &sources].concat()))
}
