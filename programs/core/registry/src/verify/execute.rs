//! `execute`: the registry builds each step's instructions and runs them by CPI with the roles of
//! the build, under the step's postconditions. A step reads its accounts through the positions in
//! `StepArgs::accounts`, so the bundle passes each address once.
//!
//! A step's checks read the documents and the accounts in [`check_step`], which returns owned data
//! only. The callees write accounts that those reads borrow, so every borrow ends before the first
//! CPI. The guards of a step are snapshot before its calls and evaluated after them, so a step
//! never evaluates the guards of another.
//!
//! A step can read what an earlier step added to a holding ([`crate::verify::chained`]). `execute`
//! measures the amount after the guards of the earlier step hold, and the later step builds with it.
//!
//! The declared principal's guards run their before hooks ahead of the first step and their after
//! hooks behind the last step. The relay fee moves after the after hooks, because a guard counts
//! the fee from its claim and would count a transfer between the hooks twice.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use anchor_lang::prelude::*;
use intents_engine::{PresentSigner, SignerKind};
use intents_guards::{guarded_addresses, Meta, Snapshot};
use intents_spec::{AccountRole, Address as SpecAddress, Runs};
use pinocchio::cpi::invoke_with_slice;
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::RegistryError;
use crate::instructions::{Execute, ExecuteArgs, StepArgs};
use crate::state::index::ReleaseCutoff;
use crate::state::scope::ScopeAccount;
use crate::state::spec_address;
use crate::verify::build::{BuildSource, Built, StepBuild};
use crate::verify::chain::PassedAccounts;
use crate::verify::chained::{
    ChainedInputs, ChainedMask, IncreaseOutput, Landed, StepOutput, UnmeasuredOutput, UnspentOutputs,
};
use crate::verify::guard_hooks::{GuardHooks, HookedBundle};
use crate::verify::guards::{evaluate, snapshot, BorrowedAccounts};
use crate::verify::nested::{self, NestedRules};
use crate::verify::program_recipe::{RentPayer, ResultAccount};
use crate::verify::registry::ResolvedRecipe;
use crate::verify::scope::{self, Binding, Governing, LabelBook};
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
    let bundle = Bundle::check(&lookup, args)?;

    bundle.hooks().map_or(Ok(()), GuardHooks::before)?;

    let mut landed = UnspentOutputs::new(&args.steps);
    for (position, step) in args.steps.iter().enumerate() {
        let links = StepLinks { chained_inputs: landed.take(step)?, read_outputs: landed.read_outputs(position) };
        landed.add(check_step(&lookup, step, &links, &bundle)?.run()?);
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
    enforced_scope: Option<AccountView>,
    hooks: Option<GuardHooks>,
    relay_fee: Option<NonZeroU64>,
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

        let binding = scope::binding(&spec_address(signer.address()), |address| lookup.view(address))?;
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
        let enforced_scope = binding.enforced().map(Governing::view);

        let book = args.labels.as_ref().map(|labels| &labels.book);

        Ok(Self { principal: Some(Principal { signer, enforced_scope, hooks, relay_fee }), cutoff, book })
    }

    fn hooks(&self) -> Option<&GuardHooks> {
        self.principal.as_ref().and_then(|principal| principal.hooks.as_ref())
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

    /// The step's versions passed the declared principal's minimum version age, so another
    /// principal's scope must not ask for a longer one.
    fn check_scope(&self, scoped: &ScopedStep<'_, '_>, input: &SpecAddress, lookup: &Lookup<'_>) -> Result<()> {
        let enforced = match self.declared(input) {
            Some(principal) => principal.enforced_scope.map(ScopeAccount::load).transpose()?,
            None => match scope::binding(input, |address| lookup.view(address))? {
                Binding::Unscoped | Binding::Unenforced(_) => None,
                Binding::Enforced(governing) => Some(governing.within(self.cutoff)?),
                Binding::Guarded(..) => return Err(RegistryError::ScopeGuardUnavailable.into()),
            },
        };

        let Some(scope) = enforced else { return Ok(()) };
        let book = LabelBook { owner: input, hint: self.book, accounts: lookup.remaining };
        scope::check(&scope, scoped.resolved.recipe(), scoped.chained, &book)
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
    chained_inputs: ChainedInputs<u64>,
    read_outputs: Vec<StepOutput>,
}

/// A step after its checks, with nothing borrowed from an account.
struct PreparedStep {
    calls: Vec<Call>,
    snapshot: Snapshot,
    read_outputs: Vec<UnmeasuredOutput>,
    /// The guarded accounts in the snapshot's order, then the fee payer when a read output can
    /// measure it and it is not one of them.
    evaluated: Vec<AccountView>,
}

impl PreparedStep {
    /// The amount of each output that a later step reads.
    fn run(self) -> Result<Vec<Landed<u64>>> {
        self.calls.iter().try_for_each(Call::invoke)?;

        let borrowed = BorrowedAccounts::of(&self.evaluated)?;
        let after = borrowed.guarded();
        evaluate(&self.snapshot, &after)?;

        self.read_outputs.iter().map(|output| output.measure(&after)).collect()
    }
}

/// One built instruction with the view of each account, run with the build's roles.
struct Call {
    program: AccountView,
    accounts: Vec<CallAccount>,
    data: Vec<u8>,
}

struct CallAccount {
    view: AccountView,
    role: AccountRole,
}

impl Call {
    /// `chain` is the step's own accounts, which a built instruction names most, so the search
    /// starts there.
    fn of(lookup: &Lookup<'_>, chain: &[AccountView], instruction: &SpanInstruction<'_>) -> Result<Self> {
        let in_chain = |address: &SpecAddress| chain.iter().find(|view| view.address().as_ref() == address.0).copied();
        let find = |address: &SpecAddress| {
            in_chain(address).or_else(|| lookup.view(address)).ok_or(RegistryError::WrongInstruction)
        };
        let account =
            |meta: &Meta| -> Result<CallAccount> { Ok(CallAccount { view: find(&meta.address)?, role: meta.role }) };

        Ok(Self {
            program: find(&instruction.program)?,
            accounts: collect_sized(instruction.accounts.iter().map(account))?,
            data: instruction.data.to_vec(),
        })
    }

    /// The one place that issues a CPI with a built instruction.
    fn invoke(&self) -> Result<()> {
        let metas: Vec<InstructionAccount<'_>> = self
            .accounts
            .iter()
            .map(|account| {
                InstructionAccount::new(account.view.address(), account.role.writable(), account.role.signer())
            })
            .collect();
        let views: Vec<&AccountView> = self.accounts.iter().map(|account| &account.view).collect();
        let instruction = InstructionView { program_id: self.program.address(), data: &self.data, accounts: &metas };

        invoke_with_slice(&instruction, &views)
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
    let approved = loaded.recipe(&core, payers.borrow(), Runs::Execute, ChainedMask::NONE, &bundle.cutoff)?;

    let result_account = ResultAccount::top_up(approved.recipe(), loaded.chain, &lookup.rent_payer)?;
    let chain = PassedAccounts::borrow_except(loaded.chain, result_account.map(|account| account.position))?;
    let resolved = approved.resolve(&chain)?;
    let recipe = resolved.recipe();
    let principal = bundle.principal.as_ref().map(|principal| spec_address(principal.signer.address()));
    let wallets: Vec<SpecAddress> = principal.into_iter().chain([payers.fee, payers.rent]).collect();
    check_new_accounts(resolved.signers(), &wallets, |address| lookup.view(address))?;
    bundle.check_scopes(&ScopedStep { resolved: &resolved, chained: ChainedMask::of(step)? }, lookup)?;
    links.chained_inputs.check_sinks(recipe, step.outputs)?;

    let program_data = loaded.accounts.program_data;
    let source =
        BuildSource { chain: &chain, step: &core, supplied: step.supplied, program_data, cutoff: &bundle.cutoff };
    let built = match StepBuild::of(recipe)? {
        StepBuild::Static => source.build_static(recipe)?,
        StepBuild::Program => source.call_builder(&resolved, RentPayer { view: &lookup.rent_payer, result_account })?,
        StepBuild::Supplied => source.supplied(recipe, loaded.accounts.own)?,
    };
    nested::check(recipe, step.outputs, &loaded.accounts.nested, NestedRules::Executed, &bundle.cutoff)?;

    let topped_up = result_account.map_or(0, |account| account.topped_up);
    let rent_cap = step.rent_cap.checked_sub(topped_up).ok_or(RegistryError::RentCapExceeded)?;
    let result_address = result_account.map(|account| spec_address(account.view.address()));
    let executors = bundle.hooks().into_iter().flat_map(GuardHooks::executors);
    let reserved: Vec<SpecAddress> = executors.chain(result_address).collect();
    let step_span = StepSpan {
        resolved: &resolved,
        lookup,
        chain: loaded.chain,
        rent_cap,
        reserved: &reserved,
        read_outputs: &links.read_outputs,
    };

    step_span.prepare(&built, step.outputs)
}

/// The rules over a step's built instructions, then the snapshot of its guards.
struct StepSpan<'c, 'r> {
    resolved: &'c ResolvedRecipe<'r>,
    lookup: &'c Lookup<'c>,
    chain: &'c [AccountView],
    rent_cap: u64,
    /// The executor PDAs of the bundle and the step's result account.
    reserved: &'c [SpecAddress],
    read_outputs: &'c [StepOutput],
}

impl StepSpan<'_, '_> {
    #[inline(never)]
    fn prepare(&self, built: &Built<'_>, outputs: &[u8]) -> Result<PreparedStep> {
        let instructions = &built.instructions;
        built.refuse_registry_instructions()?;
        refuse_reserved(instructions, self.reserved)?;

        let named = span::check(self.resolved, &RunningCalls::executed(instructions), &self.allowed_signers())?;

        let guarded = self.guarded(&named)?;
        let snapshot = snapshot(self.resolved, outputs, &named, &guarded, self.rent_cap)?;

        let fee_payer = self.lookup.fee_payer;
        let measures_fee_payer =
            !self.read_outputs.is_empty() && guarded.iter().all(|view| view.address() != fee_payer.address());
        let mut evaluated = guarded;
        evaluated.extend(measures_fee_payer.then_some(fee_payer));
        let read_outputs = self.unmeasured_outputs(outputs, &evaluated)?;
        let calls =
            collect_sized(instructions.iter().map(|instruction| Call::of(self.lookup, self.chain, instruction)))?;

        Ok(PreparedStep { calls, snapshot, read_outputs, evaluated })
    }

    fn unmeasured_outputs(&self, outputs: &[u8], evaluated: &[AccountView]) -> Result<Vec<UnmeasuredOutput>> {
        if self.read_outputs.is_empty() {
            return Ok(Vec::new());
        }

        let borrowed = BorrowedAccounts::of(evaluated)?;
        let accounts = borrowed.guarded();
        let recipe = self.resolved.recipe();
        let unmeasured = |output: &StepOutput| {
            UnmeasuredOutput::of(recipe, IncreaseOutput::of(recipe, outputs, *output)?, &accounts)
        };

        self.read_outputs.iter().map(unmeasured).collect()
    }

    /// The fee payer, the rent payer, and each signer input that signs the transaction. No other
    /// signer of the transaction signs a built instruction, because no guard keeps its accounts.
    fn allowed_signers(&self) -> Vec<SpecAddress> {
        let signs = |input: &SpecAddress| self.lookup.view(input).is_some_and(|view| Signer::load(view).is_ok());
        let signing_inputs = self.resolved.signer_inputs().iter().copied().filter(signs);
        let payers = self.lookup.payers();

        signing_inputs.chain([payers.fee, payers.rent]).collect()
    }

    /// The accounts that the built instructions can change, as `guarded_addresses` orders them.
    fn guarded(&self, named: &[Meta]) -> Result<Vec<AccountView>> {
        let view = |address: SpecAddress| self.lookup.view(&address).ok_or(RegistryError::WrongGuardedAccounts.into());

        guarded_addresses(named.iter().copied()).into_iter().map(view).collect()
    }
}

/// No built instruction names an executor PDA of the bundle or the step's result account.
fn refuse_reserved(built: &[SpanInstruction<'_>], reserved: &[SpecAddress]) -> Result<()> {
    let names_reserved = built.iter().any(|instruction| reserved.iter().any(|address| instruction.names(address)));
    require!(!names_reserved, RegistryError::ReservedAccountInSpan);

    Ok(())
}
