//! `execute`: the registry builds each step's instructions and runs them by CPI with the roles of
//! the build, under the step's postconditions. A step reads its accounts through the positions in
//! `StepArgs::accounts`, so the bundle passes each address once.
//!
//! A step's checks read the documents and the accounts in [`check_step`], which returns owned data
//! only. The callees write accounts that those reads borrow, so every borrow ends before the first
//! CPI. The guards of a step are snapshot before its calls and evaluated after them, so a step
//! never evaluates the guards of another.
//!
//! A step can read what an earlier step added to a holding, or a field of an account that it wrote
//! ([`crate::verify::chained`]). `execute` measures the value after the guards of the earlier step
//! hold, and the later step builds with it.
//!
//! The declared principal's guards run their before hooks ahead of the first step and their after
//! hooks behind the last step. The relay fee moves after the after hooks, because a guard counts
//! the fee from its claim and would count a transfer between the hooks twice.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use anchor_lang::prelude::*;
use intents_engine::{PresentSigner, SignerKind};
use intents_guards::{guarded_accounts, Snapshot};
use intents_spec::{Address as SpecAddress, Runs};
use pinocchio::instruction::InstructionAccount;

use crate::error::RegistryError;
use crate::instructions::{Execute, ExecuteArgs, StepArgs, OWN_SCOPE};
use crate::state::index::ReleaseCutoff;
use crate::state::scope::ScopeAccount;
use crate::state::spec_address;
use crate::verify::build::{BuildSource, Built, StepBuild};
use crate::verify::chain::PassedAccounts;
use crate::verify::chained::{
    ChainedInputs, ChainedMask, MeasuredOutput, SourceOutput, StepOutput, UnmeasuredOutput, UnspentOutputs,
};
use crate::verify::cpi::{self, CpiAccount};
use crate::verify::guard_calls;
use crate::verify::guard_hooks::{GuardHooks, HookedBundle};
use crate::verify::guards::{evaluate, snapshot, BorrowedAccounts};
use crate::verify::nested::{self, NestedRules};
use crate::verify::program_recipe::{RentPayer, ResultAccount};
use crate::verify::registry::{RecipeInputs, ResolvedRecipe};
use crate::verify::scope::{self, Binding, Governing, LabelBook, OwnScope};
use crate::verify::span::{self, RunningCalls, SpanInstruction};
use crate::verify::step::{check_new_accounts, LoadedStep, Lookup};
use crate::verify::{check_unexpired, collect_sized};

pub fn execute(accounts: &Execute, remaining: &[AccountView], args: &ExecuteArgs<'_>) -> Result<()> {
    check_unexpired(args.expires_at)?;

    let lookup = Lookup {
        fee_payer: *accounts.fee_payer.account(),
        rent_payer: *accounts.rent_payer.account(),
        system_program: *accounts.system_program.account(),
        remaining,
    };
    let mut bundle = Bundle::check(&lookup, args)?;

    bundle.hooks_mut().map_or(Ok(()), GuardHooks::before)?;

    let mut measured = UnspentOutputs::new(&args.steps);
    for (position, step) in args.steps.iter().enumerate() {
        let links = StepLinks { chained_inputs: measured.take(step)?, read_outputs: measured.read_outputs(position) };
        measured.add(check_step(&lookup, step, &links, &bundle)?.run()?);
    }

    bundle.hooks().map_or(Ok(()), GuardHooks::after)?;

    bundle.pay_relay_fee(&lookup.fee_payer)
}

/// The declared principal, once the bundle holds as `execute` requires. It is `None` when the fee
/// payer signs the transaction itself: no scope or guard binds it, and it pays no relay fee. The
/// minimum version age of its scope resolves the interface of each step.
struct Bundle<'a> {
    principal: Option<Principal>,
    cutoff: ReleaseCutoff,
    /// The label book that the label hints name, which an `in label book` limit reads.
    book: Option<&'a Address>,
}

/// The declared principal, which signs and is not the fee payer. `hooks` is set when its binding is
/// `Guarded`.
struct Principal {
    signer: Signer,
    enforced_scope: Option<EnforcedScope>,
    hooks: Option<GuardHooks>,
    relay_fee: Option<NonZeroU64>,
}

/// The scope that `execute` applies to the declared principal, and the principal's own scope.
#[derive(Clone, Copy)]
struct EnforcedScope {
    governing: AccountView,
    own_scope: AccountView,
}

/// A scope that binds a step's principal, and the principal's own scope, which an `in label book`
/// limit never admits.
struct AppliedScope {
    scope: ScopeAccount,
    own_scope: AccountView,
}

impl AppliedScope {
    fn load(enforced: EnforcedScope) -> Result<Self> {
        Ok(Self { scope: ScopeAccount::load(enforced.governing)?, own_scope: enforced.own_scope })
    }
}

/// What the scopes of a step's principals read.
struct ScopedStep<'s, 'a> {
    resolved: &'s ResolvedRecipe<'a>,
    chained: ChainedMask,
}

impl<'a> Bundle<'a> {
    fn check(lookup: &Lookup<'_>, args: &'a ExecuteArgs<'_>) -> Result<Self> {
        let relay_fee =
            args.relay_fee.map(|fee| NonZeroU64::new(fee).ok_or(RegistryError::RelayFeeInvalid)).transpose()?;
        require!(!args.steps.is_empty() || relay_fee.is_some(), RegistryError::NoSteps);

        let Some(slot) = args.principal else {
            require!(relay_fee.is_none(), RegistryError::RelayFeeInvalid);
            require!(args.guards.is_empty(), RegistryError::WrongGuardAccounts);

            return Ok(Self { principal: None, cutoff: ReleaseCutoff::NONE, book: None });
        };

        let view = slot.of(lookup.remaining).copied().ok_or(RegistryError::WrongStepAccounts)?;
        let signer = Signer::load(view).map_err(|_| RegistryError::PrincipalNotSigner)?;
        require!(signer.address() != lookup.fee_payer.address(), RegistryError::RelayFeeInvalid);

        let own_scope = *OWN_SCOPE.of(lookup.remaining).ok_or(RegistryError::ScopeMissing)?;
        let own_scope = OwnScope::stated(&spec_address(signer.address()), own_scope)?;
        let binding = scope::binding(own_scope, |address| lookup.view(address))?;
        let hooks = match &binding {
            Binding::Guarded(governing, guards) => {
                Some(GuardHooks::check(HookedBundle { governing, guards, principal: view, args, lookup })?)
            }
            Binding::Unscoped | Binding::Unenforced(_) | Binding::Enforced(_) => {
                require!(args.guards.is_empty(), RegistryError::WrongGuardAccounts);

                None
            }
        };

        let cutoff = binding.enforced().map_or(ReleaseCutoff::NONE, Governing::cutoff);
        let enforced_scope = binding
            .enforced()
            .map(|governing| EnforcedScope { governing: governing.view(), own_scope: governing.own_scope() });

        let book = args.book.as_ref();

        Ok(Self { principal: Some(Principal { signer, enforced_scope, hooks, relay_fee }), cutoff, book })
    }

    fn hooks(&self) -> Option<&GuardHooks> {
        self.principal.as_ref().and_then(|principal| principal.hooks.as_ref())
    }

    fn hooks_mut(&mut self) -> Option<&mut GuardHooks> {
        self.principal.as_mut().and_then(|principal| principal.hooks.as_mut())
    }

    /// Each step principal is the declared principal, or an authority input that is no payer. Only
    /// the declared principal's guards run, so any other principal with a guarded scope fails.
    fn check_scopes(&self, scoped: &ScopedStep<'_, '_>, lookup: &Lookup<'_>) -> Result<()> {
        let payers = scoped.resolved.recipe().payers();
        let bound = |signer: &&PresentSigner| match signer.kind {
            SignerKind::Authority => self.declared(&signer.address).is_some() || !payers.pays(&signer.address),
            SignerKind::NewAccount => false,
        };

        let mut principals = scoped.resolved.signers().iter().filter(bound);
        principals.try_for_each(|signer| self.check_scope(scoped, &signer.address, lookup))
    }

    fn declared(&self, address: &SpecAddress) -> Option<&Principal> {
        self.principal.as_ref().filter(|principal| spec_address(principal.signer.address()) == *address)
    }

    fn check_scope(&self, scoped: &ScopedStep<'_, '_>, input: &SpecAddress, lookup: &Lookup<'_>) -> Result<()> {
        let Some(applied) = self.applied_scope(input, lookup)? else { return Ok(()) };
        let book =
            LabelBook { owner: input, own_scope: applied.own_scope, book: self.book, accounts: lookup.remaining };

        scope::check(&applied.scope, scoped.resolved.recipe(), scoped.chained, &book)
    }

    /// The scope that binds `input`, when one does. The step's versions passed the declared
    /// principal's minimum version age, so another principal's scope must not ask for a longer one.
    fn applied_scope(&self, input: &SpecAddress, lookup: &Lookup<'_>) -> Result<Option<AppliedScope>> {
        if let Some(principal) = self.declared(input) {
            return principal.enforced_scope.map(AppliedScope::load).transpose();
        }

        let find = |address: &SpecAddress| lookup.view(address);
        match scope::binding(OwnScope::at_its_address(input, find)?, find)? {
            Binding::Unscoped | Binding::Unenforced(_) => Ok(None),
            Binding::Enforced(governing) => {
                let own_scope = governing.own_scope();

                Ok(Some(AppliedScope { scope: governing.within(self.cutoff)?, own_scope }))
            }
            Binding::Guarded(..) => Err(RegistryError::ScopeGuardUnavailable.into()),
        }
    }

    fn pay_relay_fee(&self, fee_payer: &AccountView) -> Result<()> {
        let Some(principal) = &self.principal else { return Ok(()) };
        let Some(fee) = principal.relay_fee else { return Ok(()) };
        let from = principal.signer.account();
        let transfer = pinocchio_system::instructions::Transfer { from, to: fee_payer, lamports: fee.get() };

        transfer.invoke()
    }
}

/// What a step reads from the earlier steps, and what the later steps read from it.
struct StepLinks {
    chained_inputs: ChainedInputs<u128>,
    read_outputs: Vec<StepOutput>,
}

/// A step after its checks, with nothing borrowed from an account.
struct PreparedStep {
    calls: Vec<SpanInstruction<'static>>,
    snapshot: Snapshot,
    read_outputs: Vec<UnmeasuredOutput>,
    /// The guarded accounts in the snapshot's order, then the fee payer when a read output can
    /// measure it and it is not one of them.
    evaluated: Vec<AccountView>,
    /// How many accounts of `evaluated` are guarded: the accounts that the calls can write.
    guarded: usize,
}

impl PreparedStep {
    /// The value of each output that a later step reads.
    fn run(self) -> Result<Vec<MeasuredOutput<u128>>> {
        self.calls.iter().try_for_each(invoke)?;

        let borrowed = BorrowedAccounts::of(&self.evaluated)?;
        let after = borrowed.guarded();
        evaluate(&self.snapshot, &after)?;

        let written = after.get(..self.guarded).unwrap_or_default();
        collect_sized(self.read_outputs.iter().map(|output| output.measure(&after, written)))
    }
}

/// The one place that issues a CPI with a built instruction. The step's guard call, which
/// [`guard_calls::check`] allowed, runs signed by its guard's executor.
fn invoke(call: &SpanInstruction<'_>) -> Result<()> {
    let executor = guard_calls::CallExecutor::of(call)?;
    let signs = |address: &Address| executor.as_ref().is_some_and(|executor| executor.address == *address);
    let accounts = call.accounts.iter().map(|account| {
        let address = account.key.address();
        let meta = InstructionAccount::new(address, account.role.writable(), account.role.signer() || signs(address));

        CpiAccount { view: &account.key, meta }
    });

    match &executor {
        Some(executor) => executor.invoke(call.program.address(), &call.data, accounts),
        None => cpi::invoke_signed(call.program.address(), &call.data, accounts, &[]),
    }
}

/// Every read of the step's documents and accounts. The borrows end when it returns.
#[inline(never)]
fn check_step(lookup: &Lookup<'_>, step: &StepArgs<'_>, links: &StepLinks, bundle: &Bundle) -> Result<PreparedStep> {
    let intent = links.chained_inputs.fill(step.intent)?;
    let step = &StepArgs { intent: &intent, ..*step };

    let core = step.core();
    let passed = lookup.step_accounts(step.accounts)?;
    let loaded = LoadedStep::load(&passed, &core)?;
    let payers = lookup.payers();
    let mut slot = None;
    let inputs = RecipeInputs::of(&core, payers.borrow(), ChainedMask::NONE);
    let approved = loaded.recipe(&mut slot, inputs, Runs::Execute, &bundle.cutoff)?;

    let result_account = ResultAccount::top_up(approved.recipe(), loaded.chain, &lookup.rent_payer)?;
    let chain = PassedAccounts::borrow_except(loaded.chain, result_account.map(|account| account.position))?;
    let resolved = approved.resolve(&chain)?;
    let recipe = resolved.recipe();
    let principal = bundle.principal.as_ref().map(|principal| spec_address(principal.signer.address()));
    // Without a principal, the fee payer fills its place.
    let wallets = [payers.fee, payers.rent, principal.unwrap_or(payers.fee)];
    check_new_accounts(resolved.signers(), &wallets, |address| lookup.view(address))?;
    bundle.check_scopes(&ScopedStep { resolved: &resolved, chained: ChainedMask::of(step)? }, lookup)?;
    links.chained_inputs.check_sinks(recipe, step.outputs)?;

    let program_data = loaded.accounts.program_data;
    let source = BuildSource {
        chain: &chain,
        step: &core,
        supplied: step.supplied,
        program_data,
        cutoff: &bundle.cutoff,
        accounts: lookup,
    };
    let built = match StepBuild::of(recipe)? {
        StepBuild::Static => source.build_static(&resolved)?,
        StepBuild::Program => source.call_builder(&resolved, RentPayer { view: &lookup.rent_payer, result_account })?,
        StepBuild::Supplied => source.supplied(recipe, loaded.accounts.own)?,
    };
    nested::check(recipe, step.outputs, &loaded.accounts.nested, NestedRules::Executed, &bundle.cutoff)?;

    let topped_up = result_account.map_or(0, |account| account.topped_up);
    let rent_cap = step.rent_cap.checked_sub(topped_up).ok_or(RegistryError::RentCapExceeded)?;
    let result_address = result_account.map(|account| spec_address(account.view.address()));
    let executors = bundle.hooks().into_iter().flat_map(GuardHooks::executors);
    let reserved: Vec<SpecAddress> = executors.chain(result_address).collect();
    let step_span =
        StepSpan { resolved: &resolved, lookup, rent_cap, reserved: &reserved, read_outputs: &links.read_outputs };

    step_span.prepare(built, step.outputs)
}

/// The rules over a step's built instructions, then the snapshot of its guards.
struct StepSpan<'c, 'r> {
    resolved: &'c ResolvedRecipe<'r>,
    lookup: &'c Lookup<'c>,
    rent_cap: u64,
    /// The executor PDAs of the bundle and the step's result account.
    reserved: &'c [SpecAddress],
    read_outputs: &'c [StepOutput],
}

impl StepSpan<'_, '_> {
    #[inline(never)]
    fn prepare(&self, built: Built<'_>, outputs: &[u8]) -> Result<PreparedStep> {
        let instructions = &built.instructions;
        built.refuse_registry_instructions()?;
        guard_calls::check(instructions, self.resolved.recipe())?;
        refuse_reserved(instructions, self.reserved)?;

        span::check(self.resolved, &RunningCalls::executed(instructions), &self.allowed_signers())?;

        let named = instructions.iter().flat_map(|instruction| instruction.accounts.iter().copied());
        let guarded: Vec<AccountView> =
            guarded_accounts(named.clone()).into_iter().map(|account| account.key).collect();
        let snapshot = snapshot(self.resolved, outputs, named, &guarded, self.rent_cap)?;

        let fee_payer = self.lookup.fee_payer;
        let measures_fee_payer =
            !self.read_outputs.is_empty() && guarded.iter().all(|view| view.address() != fee_payer.address());
        let guarded_count = guarded.len();
        let mut evaluated = guarded;
        evaluated.extend(measures_fee_payer.then_some(fee_payer));
        let read_outputs = self.unmeasured_outputs(outputs, &evaluated)?;
        let calls = built.instructions.into_iter().map(SpanInstruction::into_owned).collect();

        Ok(PreparedStep { calls, snapshot, read_outputs, evaluated, guarded: guarded_count })
    }

    fn unmeasured_outputs(&self, outputs: &[u8], evaluated: &[AccountView]) -> Result<Vec<UnmeasuredOutput>> {
        if self.read_outputs.is_empty() {
            return Ok(Vec::new());
        }

        let borrowed = BorrowedAccounts::of(evaluated)?;
        let accounts = borrowed.guarded();
        let recipe = self.resolved.recipe();
        let unmeasured =
            |output: &StepOutput| UnmeasuredOutput::of(recipe, SourceOutput::of(recipe, outputs, *output)?, &accounts);

        collect_sized(self.read_outputs.iter().map(unmeasured))
    }

    /// The fee payer, the rent payer, and each signer input that signs the transaction. No other
    /// signer of the transaction signs a built instruction, because no guard keeps its accounts.
    fn allowed_signers(&self) -> Vec<SpecAddress> {
        let signs = |input: &SpecAddress| self.lookup.view(input).is_some_and(|view| Signer::load(view).is_ok());
        let signing_inputs = self.resolved.signer_inputs().iter().copied().filter(signs);
        let payers = self.lookup.payers();

        signing_inputs.chain([payers.fee, payers.rent]).collect()
    }
}

/// No built instruction names an executor PDA of the bundle or the step's result account, except the
/// one guard call that [`guard_calls::check`] allows, which names its guard's executor.
fn refuse_reserved(built: &[SpanInstruction<'_>], reserved: &[SpecAddress]) -> Result<()> {
    let mut checked = built.iter().filter(|instruction| !guard_calls::is_guard_call(instruction));
    let names_reserved = checked.any(|instruction| reserved.iter().any(|address| instruction.names(address)));
    require!(!names_reserved, RegistryError::ReservedAccountInSpan);

    Ok(())
}
