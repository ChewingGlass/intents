//! `execute`: the registry builds each step's instructions and runs them by CPI with the roles of
//! the build, under the step's postconditions. A step reads its accounts through the positions in
//! `StepArgs::accounts`, so the bundle passes each address once.
//!
//! A step's checks read the documents and the accounts in [`prepare`], which returns owned data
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
use intents_engine::{Recipe, ASSOCIATED_TOKEN_PROGRAM};
use intents_guards::{guarded_addresses, Meta, Snapshot};
use intents_spec::chain::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};
use intents_spec::{AccountRole, Address as SpecAddress, RecipeKind, Runs};
use pinocchio::cpi::invoke_with_slice;
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::RegistryError;
use crate::instructions::{Execute, ExecuteArgs, StepArgs};
use crate::state::fresh::FreshAccount;
use crate::state::spec_address;
use crate::verify::chain::PassedAccounts;
use crate::verify::chained::{
    ChainedInputs, ChainedMask, IncreaseOutput, Landed, StepOutput, UnmeasuredOutput, UnspentOutputs,
};
use crate::verify::guard_hooks::{GuardHooks, HookedBundle};
use crate::verify::guards::{evaluate, snapshot, BorrowedAccounts};
use crate::verify::nested::{self, NestedRules};
use crate::verify::program_recipe::{self, BuilderApproval, CalledRecipe, RentPayer, ResultAccount};
use crate::verify::registry::ApprovedRecipe;
use crate::verify::scope::{self, Governing};
use crate::verify::span::{self, check_signers, SpanInstruction, SpanPayers};
use crate::verify::step::{LoadedStep, Lookup};
use crate::verify::PayerAddresses;
use crate::verify::{
    check_unexpired, recipe_kind, refused, remote_recipe, resolve, signer_inputs, static_recipe, stored_message,
};

const SYSTEM_PROGRAM: SpecAddress = SpecAddress([0; 32]);

/// The programs that any build may call besides the implementation's address table.
pub(super) const ALWAYS_ALLOWED: [SpecAddress; 4] =
    [SYSTEM_PROGRAM, TOKEN_PROGRAM, TOKEN_2022_PROGRAM, ASSOCIATED_TOKEN_PROGRAM];

pub fn execute(accounts: &Execute, remaining: &[AccountView], args: &ExecuteArgs<'_>) -> Result<()> {
    check_unexpired(args.expires_at)?;

    let lookup = Lookup {
        fixed: [*accounts.fee_payer.account(), *accounts.rent_payer.account(), *accounts.system_program.account()],
        remaining,
    };
    let bundle = Bundle::check(&lookup, args)?;

    bundle.hooks.iter().try_for_each(GuardHooks::before)?;

    let mut landed = UnspentOutputs::new(&args.steps);
    for (position, step) in args.steps.iter().enumerate() {
        let links = StepLinks { chained_inputs: landed.take(step)?, read_outputs: landed.read_outputs(position) };
        landed.add(prepare(&lookup, step, &links, &bundle)?.run()?);
    }

    bundle.hooks.iter().try_for_each(GuardHooks::after)?;

    bundle.pay_relay_fee(lookup.fee_payer())
}

/// The declared principal, the hooks of its guards and the relay fee, once the bundle holds them as
/// `execute` requires.
struct Bundle {
    principal: Option<Principal>,
    hooks: Option<GuardHooks>,
    relay_fee: Option<NonZeroU64>,
}

struct Principal {
    signer: Signer,
    governing: Option<Governing>,
}

/// What the scopes of a step's principals read.
struct ScopedStep<'s, 'a> {
    recipe: &'s Recipe<'a>,
    signer_inputs: &'s [SpecAddress],
    chained: ChainedMask,
}

impl Bundle {
    /// A relay fee needs a principal, which signs and is not the fee payer. A user who pays the fee
    /// declares no principal: the key signs the transaction itself, so no scope or guard can bind
    /// it. A principal's guards apply once its own scope is `Enforced`.
    fn check(lookup: &Lookup<'_>, args: &ExecuteArgs<'_>) -> Result<Self> {
        let relay_fee =
            args.relay_fee.map(|fee| NonZeroU64::new(fee).ok_or(RegistryError::RelayFeeInvalid)).transpose()?;
        require!(!args.steps.is_empty() || relay_fee.is_some(), RegistryError::NoSteps);

        let Some(slot) = args.principal else {
            require!(relay_fee.is_none(), RegistryError::RelayFeeInvalid);
            require!(args.guards.is_empty(), RegistryError::WrongGuardAccounts);

            return Ok(Self { principal: None, hooks: None, relay_fee });
        };

        let view = slot.of(lookup.remaining).copied().ok_or(RegistryError::WrongStepAccounts)?;
        let signer = Signer::load(view).map_err(|_| RegistryError::PrincipalNotSigner)?;
        require!(signer.address() != lookup.fee_payer().address(), RegistryError::RelayFeeInvalid);

        let governing = scope::governing(&spec_address(signer.address()), |address| lookup.view(address))?;
        let guarded = governing.as_ref().filter(|governing| governing.enforced && !governing.guards.is_empty());
        let hooks = match guarded {
            Some(governing) => Some(GuardHooks::check(HookedBundle { governing, principal: view, args, lookup })?),
            None => {
                require!(args.guards.is_empty(), RegistryError::WrongGuardAccounts);

                None
            }
        };

        Ok(Self { principal: Some(Principal { signer, governing }), hooks, relay_fee })
    }

    fn executors(&self) -> impl Iterator<Item = SpecAddress> + '_ {
        self.hooks.iter().flat_map(GuardHooks::executors)
    }

    /// Each step principal is a signer input that is neither payer nor a fresh account. Its
    /// governing scope binds once its own scope is `Enforced`. Only the declared principal's guards
    /// run, so any other principal with a guarded scope fails.
    fn check_scopes(&self, scoped: &ScopedStep<'_, '_>, lookup: &Lookup<'_>) -> Result<()> {
        let payers = scoped.recipe.payers();
        let fresh = |input: &SpecAddress| lookup.view(input).is_some_and(|view| FreshAccount::of(&view).is_some());
        let principal = |input: &&SpecAddress| *input != payers.fee && *input != payers.rent && !fresh(input);

        scoped.signer_inputs.iter().filter(principal).try_for_each(|input| self.check_scope(scoped, input, lookup))
    }

    fn check_scope(&self, scoped: &ScopedStep<'_, '_>, input: &SpecAddress, lookup: &Lookup<'_>) -> Result<()> {
        let declared = self.principal.as_ref().filter(|principal| spec_address(principal.signer.address()) == *input);
        let found;
        let governing = match declared {
            Some(principal) => principal.governing.as_ref(),
            None => {
                found = scope::governing(input, |address| lookup.view(address))?;
                found.as_ref()
            }
        };
        let Some(governing) = governing.filter(|governing| governing.enforced) else { return Ok(()) };
        require!(declared.is_some() || governing.guards.is_empty(), RegistryError::ScopeGuardUnavailable);

        governing.allows(scoped.recipe, scoped.chained)
    }

    fn pay_relay_fee(&self, fee_payer: &AccountView) -> Result<()> {
        let (Some(fee), Some(principal)) = (self.relay_fee, &self.principal) else { return Ok(()) };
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
    /// The fee payer, then each other account that the guards name.
    guarded: Vec<AccountView>,
}

impl PreparedStep {
    /// The amount of each output that a later step reads.
    fn run(self) -> Result<Vec<Landed<u64>>> {
        self.calls.iter().try_for_each(Call::invoke)?;

        let borrowed = BorrowedAccounts::of(&self.guarded)?;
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
    fn of(lookup: &Lookup<'_>, instruction: &SpanInstruction<'_>) -> Result<Self> {
        let find = |address: &SpecAddress| lookup.view(address).ok_or(RegistryError::WrongInstruction);
        let account = |meta: &Meta| Ok(CallAccount { view: find(&meta.address)?, role: meta.role });

        Ok(Self {
            program: find(&instruction.program)?,
            accounts: instruction.accounts.iter().map(account).collect::<Result<_>>()?,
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
fn prepare(lookup: &Lookup<'_>, step: &StepArgs<'_>, links: &StepLinks, bundle: &Bundle) -> Result<PreparedStep> {
    let intent = links.chained_inputs.fill(step.intent)?;
    let step = &StepArgs { intent: &intent, ..*step };

    let passed = lookup.step_accounts(step.accounts)?;
    let loaded = LoadedStep::load(&passed, step)?;
    let payers = PayerAddresses::of(lookup.fee_payer().address(), lookup.rent_payer().address());
    let approved = loaded.recipe(step, payers.borrow(), Runs::Execute, ChainedMask::NONE)?;
    let ApprovedRecipe { mut recipe, pin } = approved;

    let result_account = ResultAccount::top_up(&recipe, loaded.chain, lookup.rent_payer())?;
    let chain = PassedAccounts::borrow_except(loaded.chain, result_account.map(|account| account.position))?;
    resolve(&mut recipe, &chain)?;
    let signer_inputs = signer_inputs(&recipe)?;
    let scoped = ScopedStep { recipe: &recipe, signer_inputs: &signer_inputs, chained: ChainedMask::of(step) };
    bundle.check_scopes(&scoped, lookup)?;
    links.chained_inputs.check_sinks(&recipe, step.outputs)?;

    let source = BuildSource {
        chain: &chain,
        step,
        signer_inputs: &signer_inputs,
        approval: BuilderApproval { pin, program_data: loaded.accounts.program_data },
    };
    let built = match recipe_kind(&recipe)? {
        RecipeKind::Static => source.build_static(&recipe)?,
        RecipeKind::Program => source.call_builder(&recipe, RentPayer { view: lookup.rent_payer(), result_account })?,
        RecipeKind::Remote | RecipeKind::Shielded => supplied(step, &recipe, loaded.accounts.own)?,
        RecipeKind::RemoteTransaction | RecipeKind::Read | RecipeKind::RemoteOutputs => {
            return Err(RegistryError::WrongRecipeKind.into());
        }
    };
    nested::check(&recipe, step.outputs, &loaded.accounts.nested, NestedRules::Executed)?;
    stored_message::check(&recipe, &loaded.accounts.nested, &built.instructions)?;

    let topped_up = result_account.map_or(0, |account| account.topped_up);
    let rent_cap = step.rent_cap.checked_sub(topped_up).ok_or(RegistryError::RentCapExceeded)?;
    let result_address = result_account.map(|account| spec_address(account.view.address()));
    let reserved: Vec<SpecAddress> = bundle.executors().chain(result_address).collect();
    let checked = CheckedStep {
        recipe: &recipe,
        signer_inputs: &signer_inputs,
        lookup,
        rent_cap,
        reserved: &reserved,
        read_outputs: &links.read_outputs,
    };

    checked.prepare(&built, step.outputs)
}

/// What a step's build reads besides the recipe.
pub(super) struct BuildSource<'s, 'a> {
    pub chain: &'s PassedAccounts<'a>,
    pub step: &'s StepArgs<'s>,
    pub signer_inputs: &'s [SpecAddress],
    pub approval: BuilderApproval<'a>,
}

/// The built instructions, and the program that built them. The registry builds a static recipe.
/// Nothing builds supplied instructions.
pub(super) struct Built<'d> {
    pub instructions: Vec<SpanInstruction<'d>>,
    builder: Option<SpecAddress>,
}

impl BuildSource<'_, '_> {
    pub fn build_static(&self, recipe: &Recipe<'_>) -> Result<Built<'static>> {
        require!(self.step.supplied.is_empty(), RegistryError::WrongRecipeKind);
        require!(static_recipe::outputs(recipe)? == self.step.outputs, RegistryError::WrongOutputs);

        Ok(Built { instructions: static_recipe::build(recipe, self.chain)?, builder: Some(spec_address(&crate::ID)) })
    }

    pub fn call_builder(&self, recipe: &Recipe<'_>, rent_payer: RentPayer<'_>) -> Result<Built<'static>> {
        require!(self.step.supplied.is_empty(), RegistryError::WrongRecipeKind);

        let called = CalledRecipe { recipe, signer_inputs: self.signer_inputs };
        let built = program_recipe::call(called, self.chain, rent_payer, self.step.nested_calls, self.approval)?;
        require!(built.outputs == self.step.outputs, RegistryError::WrongOutputs);

        Ok(Built { instructions: built.instructions, builder: Some(built.builder) })
    }
}

/// The instructions that the step supplies, whose accounts are positions in `own`.
fn supplied<'s>(step: &StepArgs<'s>, recipe: &Recipe<'_>, own: &[AccountView]) -> Result<Built<'s>> {
    let instructions = span::from_indexed(step.supplied, own)?;
    require!(!instructions.is_empty(), RegistryError::WrongInstruction);

    remote_recipe::check_outputs(recipe, step.outputs)?;
    remote_recipe::check_programs(recipe, &instructions)?;

    Ok(Built { instructions, builder: None })
}

/// The rules over a step's built instructions, then the snapshot of its guards.
struct CheckedStep<'c, 'r> {
    recipe: &'c Recipe<'r>,
    signer_inputs: &'c [SpecAddress],
    lookup: &'c Lookup<'c>,
    rent_cap: u64,
    /// The executor PDAs of the bundle and the step's result account.
    reserved: &'c [SpecAddress],
    read_outputs: &'c [StepOutput],
}

impl CheckedStep<'_, '_> {
    #[inline(never)]
    fn prepare(&self, built: &Built<'_>, outputs: &[u8]) -> Result<PreparedStep> {
        let instructions = &built.instructions;
        check_programs(self.recipe, instructions)?;
        refuse_registry_instructions(built)?;
        refuse_reserved(instructions, self.reserved)?;

        let named = span::roles(instructions);
        check_signers(&named, &self.allowed_signers())?;
        SpanPayers::of(self.recipe, self.signer_inputs)?.check_slots(instructions)?;

        let fee_payer = *self.lookup.fee_payer();
        let guarded = self.guarded(&named)?;
        let snapshot = snapshot(self.recipe, outputs, &named, &guarded, self.rent_cap)?;

        let fee = spec_address(fee_payer.address());
        let evaluated: Vec<AccountView> = core::iter::once(fee_payer)
            .chain(guarded.into_iter().filter(|view| spec_address(view.address()) != fee))
            .collect();
        let read_outputs = self.unmeasured_outputs(outputs, &evaluated)?;
        let calls = instructions.iter().map(|instruction| Call::of(self.lookup, instruction)).collect::<Result<_>>()?;

        Ok(PreparedStep { calls, snapshot, read_outputs, guarded: evaluated })
    }

    fn unmeasured_outputs(&self, outputs: &[u8], evaluated: &[AccountView]) -> Result<Vec<UnmeasuredOutput>> {
        if self.read_outputs.is_empty() {
            return Ok(Vec::new());
        }

        let borrowed = BorrowedAccounts::of(evaluated)?;
        let accounts = borrowed.guarded();
        let unmeasured = |output: &StepOutput| {
            UnmeasuredOutput::of(self.recipe, IncreaseOutput::of(self.recipe, outputs, *output)?, &accounts)
        };

        self.read_outputs.iter().map(unmeasured).collect()
    }

    /// Each signer input that signs the transaction, the fee payer, the rent payer, and each fresh
    /// account among the accounts.
    fn allowed_signers(&self) -> Vec<SpecAddress> {
        let signs = |input: &SpecAddress| self.lookup.view(input).is_some_and(|view| Signer::load(view).is_ok());
        let signing_inputs = self.signer_inputs.iter().copied().filter(signs);
        let payers = self.lookup.fixed.iter().take(2).map(|view| spec_address(view.address()));
        let fresh = self.lookup.remaining.iter().filter(|view| FreshAccount::of(view).is_some());

        signing_inputs.chain(payers).chain(fresh.map(|view| spec_address(view.address()))).collect()
    }

    /// The accounts that the built instructions can change, as `guarded_addresses` orders them.
    fn guarded(&self, named: &[Meta]) -> Result<Vec<AccountView>> {
        let fee = spec_address(self.lookup.fee_payer().address());
        let view = |address: SpecAddress| self.lookup.view(&address).ok_or(RegistryError::WrongGuardedAccounts.into());

        guarded_addresses(named.iter().copied(), &fee).into_iter().map(view).collect()
    }
}

/// Each built instruction calls a program of the implementation's address table, or one of
/// [`ALWAYS_ALLOWED`].
pub(super) fn check_programs(recipe: &Recipe<'_>, built: &[SpanInstruction<'_>]) -> Result<()> {
    let listed = recipe.implementation().implementation_addresses().map_err(|error| refused(error.into()))?;
    let allowed = |program: &SpecAddress| listed.contains(program) || ALWAYS_ALLOWED.contains(program);
    require!(built.iter().all(|instruction| allowed(&instruction.program)), RegistryError::ProgramNotListed);

    Ok(())
}

/// Only an approved static recipe or the registry's own builder emits a registry instruction, and
/// only an administration call. So no build runs `execute` again or any other intent check.
fn refuse_registry_instructions(built: &Built<'_>) -> Result<()> {
    let registry = spec_address(&crate::ID);
    let trusted = built.builder == Some(registry);
    let refused = |instruction: &SpanInstruction<'_>| {
        instruction.program == registry && !(trusted && is_administration(&instruction.data))
    };
    require!(!built.instructions.iter().any(refused), RegistryError::RegistryInstructionInSpan);

    Ok(())
}

/// Whether `data` calls an administration instruction or changes a labels list. Those can be an
/// intent's instructions, such as an approval that the registry builder builds.
fn is_administration(data: &[u8]) -> bool {
    use crate::instruction as registry;

    const ADMINISTRATION: [&[u8]; 25] = [
        registry::AddLabels::DISCRIMINATOR,
        registry::RemoveLabels::DISCRIMINATOR,
        registry::Approve::DISCRIMINATOR,
        registry::Unapprove::DISCRIMINATOR,
        registry::UpdateIndex::DISCRIMINATOR,
        registry::UpdateApprovals::DISCRIMINATOR,
        registry::Remove::DISCRIMINATOR,
        registry::SetOrganizationAuthority::DISCRIMINATOR,
        registry::Publish::DISCRIMINATOR,
        registry::CreateOrganization::DISCRIMINATOR,
        registry::SetConfig::DISCRIMINATOR,
        registry::SetDefinitionPaused::DISCRIMINATOR,
        registry::SetDefinitionPauseAuthority::DISCRIMINATOR,
        registry::SetDefinitionPauseAdmin::DISCRIMINATOR,
        registry::ScopeCreate::DISCRIMINATOR,
        registry::ScopeWiden::DISCRIMINATOR,
        registry::ScopeNarrow::DISCRIMINATOR,
        registry::ScopeSetMaximumAge::DISCRIMINATOR,
        registry::ScopeAddGuard::DISCRIMINATOR,
        registry::ScopeRemoveGuard::DISCRIMINATOR,
        registry::ScopeSetFollows::DISCRIMINATOR,
        registry::ScopeSetLock::DISCRIMINATOR,
        registry::ScopeSetAuthority::DISCRIMINATOR,
        registry::ScopeSetLoosenDelay::DISCRIMINATOR,
        registry::ScopeCancelChange::DISCRIMINATOR,
    ];

    ADMINISTRATION.iter().any(|discriminator| data.starts_with(discriminator))
}

/// No built instruction names an executor PDA of the bundle or the step's result account.
fn refuse_reserved(built: &[SpanInstruction<'_>], reserved: &[SpecAddress]) -> Result<()> {
    let names_reserved = built.iter().any(|instruction| reserved.iter().any(|address| instruction.names(address)));
    require!(!names_reserved, RegistryError::ReservedAccountInSpan);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_always_allowed_programs_are_system_and_the_token_programs() {
        let named = [
            "11111111111111111111111111111111",
            "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
            "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
            "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
        ];
        let addresses = named.map(|text| spec_address(&text.parse::<Address>().unwrap()));

        assert_eq!(ALWAYS_ALLOWED, addresses);
    }

    fn registry_call(data: &'static [u8]) -> SpanInstruction<'static> {
        SpanInstruction {
            program: spec_address(&crate::ID),
            accounts: Vec::new(),
            data: alloc::borrow::Cow::Borrowed(data),
        }
    }

    fn refuses(data: &'static [u8], builder: Option<SpecAddress>) -> bool {
        let built = Built { instructions: alloc::vec![registry_call(data)], builder };

        refuse_registry_instructions(&built).is_err()
    }

    /// Only a static recipe or the registry's own builder emits a registry instruction, and only an
    /// administration call. So no build runs `execute` again.
    #[test]
    fn only_a_trusted_build_emits_an_administration_call() {
        use crate::instruction as registry;

        let registry_build = Some(spec_address(&crate::ID));
        let other_builder = Some(SpecAddress([7; 32]));

        assert!(!refuses(registry::Approve::DISCRIMINATOR, registry_build));
        assert!(!refuses(registry::AddLabels::DISCRIMINATOR, registry_build));
        assert!(refuses(registry::Approve::DISCRIMINATOR, other_builder));
        assert!(refuses(registry::Approve::DISCRIMINATOR, None));

        for data in [
            registry::Execute::DISCRIMINATOR,
            registry::BuildAdminV1::DISCRIMINATOR,
            registry::CheckRenderV1::DISCRIMINATOR,
            registry::CheckDirectV1::DISCRIMINATOR,
        ] {
            assert!(refuses(data, registry_build));
        }
    }
}
