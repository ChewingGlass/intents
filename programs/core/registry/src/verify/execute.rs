//! `execute`: the registry builds each step's instructions and runs them by CPI with the roles of
//! the build, under the step's postconditions. A step reads its accounts through the positions in
//! `StepArgs::accounts`, so the bundle passes each address once.
//!
//! A step's checks read the documents and the accounts in [`prepare`], which returns owned data
//! only. The callees write accounts that those reads borrow, so every borrow ends before the first
//! CPI. The guards of a step are snapshot before its calls and evaluated after them, so a step
//! never evaluates the guards of another.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{Recipe, ASSOCIATED_TOKEN_PROGRAM};
use intents_guards::{guarded_addresses, Meta};
use intents_inner_intent::FreshAccount;
use intents_spec::builder::IndexedInstructions;
use intents_spec::chain::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};
use intents_spec::registry::scope::{own_scope_seeds, Enforcement, Scope, SCOPE_DISCRIMINATOR};
use intents_spec::{AccountRole, Address as SpecAddress, RecipeKind};
use pinocchio::cpi::invoke_with_slice;
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::RegistryError;
use crate::instructions::{Execute, ExecuteArgs, StepArgs};
use crate::state::{owned_data, spec_address};
use crate::verify::chain::PassedAccounts;
use crate::verify::guards::{evaluate, SegmentGuards};
use crate::verify::inner::check_signers;
use crate::verify::nested::{NestedIntentAccounts, UncheckedOutputs};
use crate::verify::program_recipe::{self, BuilderApproval, BuiltList, CalledRecipe, RentPayer, ResultAccount};
use crate::verify::registry::{ApprovedRecipe, ApprovedVersions, StatedBumps};
use crate::verify::span::{self, SpanInstruction, SpanPayers};
use crate::verify::stated::StatedText;
use crate::verify::{check_unexpired, position, refused, remote_recipe, resolve, signer_inputs, static_recipe};
use crate::verify::{scope, PayerAddresses};

const SYSTEM_PROGRAM: SpecAddress = SpecAddress([0; 32]);

/// The programs that any build may call besides the implementation's address table.
const ALWAYS_ALLOWED: [SpecAddress; 4] = [SYSTEM_PROGRAM, TOKEN_PROGRAM, TOKEN_2022_PROGRAM, ASSOCIATED_TOKEN_PROGRAM];

pub fn execute(accounts: &Execute, remaining: &[AccountView], args: &ExecuteArgs<'_>) -> Result<()> {
    check_unexpired(args.expires_at)?;
    require!(!args.steps.is_empty(), RegistryError::NoSteps);

    let lookup = Lookup {
        fixed: [*accounts.fee_payer.account(), *accounts.rent_payer.account(), *accounts.system_program.account()],
        remaining,
    };

    args.steps.iter().try_for_each(|step| prepare(accounts, &lookup, step)?.run())
}

/// The accounts of the call: the fee payer, the rent payer and the System program, then the
/// remaining accounts.
struct Lookup<'v> {
    fixed: [AccountView; 3],
    remaining: &'v [AccountView],
}

impl Lookup<'_> {
    fn view(&self, address: &SpecAddress) -> Option<AccountView> {
        self.fixed.iter().chain(self.remaining).find(|view| view.address().as_ref() == address.0).copied()
    }

    fn step_accounts(&self, positions: &[u8]) -> Result<Vec<AccountView>> {
        let view = |position: &u8| self.remaining.get(usize::from(*position)).copied();

        positions.iter().map(|position| view(position).ok_or(RegistryError::WrongStepAccounts.into())).collect()
    }

    fn call(&self, instruction: &SpanInstruction<'_>) -> Result<Call> {
        let find = |address: &SpecAddress| self.view(address).ok_or(RegistryError::WrongInstruction);
        let account = |meta: &Meta| Ok(CallAccount { view: find(&meta.address)?, role: meta.role });

        Ok(Call {
            program: find(&instruction.program)?,
            accounts: instruction.accounts.iter().map(account).collect::<Result<_>>()?,
            data: instruction.data.to_vec(),
        })
    }
}

/// A step after its checks, with nothing borrowed from an account.
struct PreparedStep {
    calls: Vec<Call>,
    snapshot: Vec<u8>,
    /// The fee payer, then each other account that the guards name, as `end_intent` orders them.
    guarded: Vec<AccountView>,
}

impl PreparedStep {
    fn run(self) -> Result<()> {
        self.calls.iter().try_for_each(Call::invoke)?;

        evaluate(&self.snapshot, self.guarded.iter())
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
fn prepare(accounts: &Execute, lookup: &Lookup<'_>, step: &StepArgs<'_>) -> Result<PreparedStep> {
    let passed = lookup.step_accounts(step.accounts)?;
    let (fixed, rest) = passed.split_first_chunk::<4>().ok_or(RegistryError::WrongStepAccounts)?;
    let nested = NestedIntentAccounts::split(rest, step.nested, step.builder_program_data, None)?;
    let chain_views = step.chain_len.first(nested.own).ok_or(RegistryError::WrongRecipeAccount)?;

    let [interface_index, implementation_index, interface, implementation] = fixed;
    let versions = ApprovedVersions::load([interface_index, implementation_index, interface, implementation])?;
    let payers = PayerAddresses::of(accounts.fee_payer.address(), accounts.rent_payer.address());
    let bumps = StatedBumps { implementation: step.bumps, builder: step.builder_bumps };
    let ApprovedRecipe { mut recipe, pin } = versions.recipe(step.intent, payers.borrow(), bumps)?;
    require!(!recipe.interface().is_read(), RegistryError::WrongRecipeKind);

    let result_account = ResultAccount::top_up(&recipe, chain_views, accounts.rent_payer.account())?;
    let chain = PassedAccounts::borrow_except(chain_views, result_account.map(|account| account.position))?;
    resolve(&mut recipe, &chain)?;
    let signer_inputs = signer_inputs(&recipe)?;
    check_scopes(&recipe, &signer_inputs, lookup)?;

    let source = BuildSource {
        chain: &chain,
        own: nested.own,
        step,
        approval: BuilderApproval { pin, program_data: nested.program_data },
        rent_payer: RentPayer { view: accounts.rent_payer.account(), result_account },
        stated_build: &nested.stated_build,
    };
    let built = source.build(&recipe, &signer_inputs)?;
    nested.check_stated(&recipe, StatedText::Skipped)?;
    nested.check_output_intents(&recipe, step.outputs, &[], UncheckedOutputs::Allowed)?;

    let topped_up = result_account.map_or(0, |account| account.topped_up);
    let rent_cap = step.rent_cap.checked_sub(topped_up).ok_or(RegistryError::RentCapExceeded)?;
    let checked = CheckedStep { recipe: &recipe, signer_inputs: &signer_inputs, lookup, rent_cap };

    checked.prepare(&built, step.outputs)
}

/// What a step's build reads besides the recipe.
struct BuildSource<'s, 'a> {
    chain: &'s PassedAccounts<'a>,
    own: &'a [AccountView],
    step: &'s StepArgs<'s>,
    approval: BuilderApproval<'a>,
    rent_payer: RentPayer<'a>,
    stated_build: &'s [u8],
}

/// The built instructions, and the program that built them: `None` for a static recipe, which
/// the registry builds, and for supplied instructions, which nothing builds.
struct Built<'d> {
    instructions: Vec<SpanInstruction<'d>>,
    builder: Option<SpecAddress>,
    supplied: bool,
}

impl<'s> BuildSource<'s, '_> {
    fn build(&self, recipe: &Recipe<'_>, signer_inputs: &[SpecAddress]) -> Result<Built<'s>> {
        let outputs = self.step.outputs;

        match recipe.implementation().recipe().map_err(|error| refused(error.into()))? {
            RecipeKind::Static => {
                require!(self.step.supplied.is_empty(), RegistryError::WrongRecipeKind);
                require!(static_recipe::outputs(recipe)? == outputs, RegistryError::WrongOutputs);

                Ok(Built { instructions: static_recipe::build(recipe, self.chain)?, builder: None, supplied: false })
            }
            RecipeKind::Program => self.call_builder(recipe, signer_inputs),
            RecipeKind::Remote | RecipeKind::Shielded => {
                let supplied = self.supplied()?;
                remote_recipe::check_outputs(recipe, outputs)?;
                remote_recipe::check_programs(recipe, &supplied)?;

                Ok(Built { instructions: supplied, builder: None, supplied: true })
            }
            RecipeKind::RemoteTransaction | RecipeKind::Read | RecipeKind::RemoteOutputs => {
                Err(RegistryError::WrongRecipeKind.into())
            }
        }
    }

    /// A build too large for return data comes back as a hash, and the step supplies the
    /// instructions that it hashes.
    fn call_builder(&self, recipe: &Recipe<'_>, signer_inputs: &[SpecAddress]) -> Result<Built<'s>> {
        let called = CalledRecipe { recipe, signer_inputs };
        let built = program_recipe::call(called, self.chain, self.rent_payer, self.stated_build, self.approval)?;
        require!(built.outputs == self.step.outputs, RegistryError::WrongOutputs);

        let instructions = match built.instructions {
            BuiltList::Listed(instructions) => {
                require!(self.step.supplied.is_empty(), RegistryError::WrongRecipeKind);
                instructions
            }
            BuiltList::Hashed { .. } => {
                let supplied = self.supplied()?;
                let section = span::section(&supplied, &span::roles(&supplied))?;
                require!(supplied.len() == built.len() && built.holds(&section)?, RegistryError::WrongInstruction);
                supplied
            }
        };

        Ok(Built { instructions, builder: Some(built.builder), supplied: false })
    }

    fn supplied(&self) -> Result<Vec<SpanInstruction<'s>>> {
        let indexed = IndexedInstructions::parse(self.step.supplied)
            .map_err(|_| RegistryError::WrongInstruction)?
            .collect::<core::result::Result<Vec<_>, _>>()
            .map_err(|_| RegistryError::WrongInstruction)?;
        require!(!indexed.is_empty(), RegistryError::WrongInstruction);

        span::from_indexed(&indexed, self.own)
    }
}

/// The rules over a step's built instructions, then the snapshot of its guards.
struct CheckedStep<'c, 'r> {
    recipe: &'c Recipe<'r>,
    signer_inputs: &'c [SpecAddress],
    lookup: &'c Lookup<'c>,
    rent_cap: u64,
}

impl CheckedStep<'_, '_> {
    #[inline(never)]
    fn prepare(&self, built: &Built<'_>, outputs: &[u8]) -> Result<PreparedStep> {
        let instructions = &built.instructions;
        check_programs(self.recipe, instructions)?;
        refuse_registry_instructions(built)?;

        let named = span::roles(instructions);
        check_signers(&named, &self.allowed_signers())?;
        SpanPayers::of(self.recipe, self.signer_inputs)?.check_slots(instructions)?;

        let fee_payer = self.lookup.fixed[0];
        let guarded = self.guarded(&named)?;
        let guards =
            SegmentGuards { recipe: self.recipe, outputs, named: &named, guarded: &guarded, rent_cap: self.rent_cap };
        let snapshot = guards.snapshot()?;

        let fee = spec_address(fee_payer.address());
        let evaluated =
            core::iter::once(fee_payer).chain(guarded.into_iter().filter(|view| spec_address(view.address()) != fee));
        let calls = instructions.iter().map(|instruction| self.lookup.call(instruction)).collect::<Result<_>>()?;

        Ok(PreparedStep { calls, snapshot, guarded: evaluated.collect() })
    }

    /// Each signer input that signs the transaction, the fee payer, the rent payer, and each fresh
    /// account among the accounts.
    fn allowed_signers(&self) -> Vec<SpecAddress> {
        let signs = |input: &SpecAddress| self.lookup.view(input).is_some_and(|view| view.is_signer());
        let signing_inputs = self.signer_inputs.iter().copied().filter(signs);
        let payers = self.lookup.fixed.iter().take(2).map(|view| spec_address(view.address()));
        let fresh = self.lookup.remaining.iter().filter(|view| FreshAccount::of(view).is_some());

        signing_inputs.chain(payers).chain(fresh.map(|view| spec_address(view.address()))).collect()
    }

    /// The accounts that the built instructions can change, as `guarded_addresses` orders them.
    fn guarded(&self, named: &[Meta]) -> Result<Vec<AccountView>> {
        let fee = spec_address(self.lookup.fixed[0].address());
        let view = |address: SpecAddress| self.lookup.view(&address).ok_or(RegistryError::WrongGuardedAccounts.into());

        guarded_addresses(named.iter().copied(), &fee).into_iter().map(view).collect()
    }
}

/// Each built instruction calls a program of the implementation's address table, or one of
/// [`ALWAYS_ALLOWED`].
fn check_programs(recipe: &Recipe<'_>, built: &[SpanInstruction<'_>]) -> Result<()> {
    let listed = recipe.implementation().implementation_addresses().map_err(|error| refused(error.into()))?;
    let allowed = |program: &SpecAddress| listed.contains(program) || ALWAYS_ALLOWED.contains(program);
    require!(built.iter().all(|instruction| allowed(&instruction.program)), RegistryError::ProgramNotListed);

    Ok(())
}

/// Only an approved static recipe or the registry's own builder emits a registry instruction, and
/// only an administration call. So no build runs `execute` again or any other intent check.
fn refuse_registry_instructions(built: &Built<'_>) -> Result<()> {
    let registry = spec_address(&crate::ID);
    let trusted = !built.supplied && built.builder.is_none_or(|builder| builder == registry);
    let refused = |instruction: &SpanInstruction<'_>| {
        instruction.program == registry && (!trusted || position::checks_intents(&crate::ID, &instruction.data))
    };
    require!(!built.instructions.iter().any(refused), RegistryError::RegistryInstructionInSpan);

    Ok(())
}

/// A principal is a signer input that is neither payer nor a fresh account. Its own scope PDA must
/// be among the accounts. An empty account there means no scope, and a scope binds only once its
/// authority set `Enforced`. No scope may name a guard yet.
fn check_scopes(recipe: &Recipe<'_>, signer_inputs: &[SpecAddress], lookup: &Lookup<'_>) -> Result<()> {
    let payers = recipe.payers();
    let fresh = |input: &SpecAddress| lookup.view(input).is_some_and(|view| FreshAccount::of(&view).is_some());
    let principal = |input: &&SpecAddress| *input != payers.fee && *input != payers.rent && !fresh(input);

    signer_inputs.iter().filter(principal).try_for_each(|principal| check_scope(recipe, principal, lookup))
}

fn check_scope(recipe: &Recipe<'_>, principal: &SpecAddress, lookup: &Lookup<'_>) -> Result<()> {
    let seeds = own_scope_seeds(principal);
    let found =
        intents_engine::find_program_address(&seeds, &spec_address(&crate::ID)).ok_or(RegistryError::InvalidScope)?;
    let view = lookup.view(&found).ok_or(RegistryError::ScopeMissing)?;

    if view.data_len() == 0 && view.owned_by(&Address::default()) {
        return Ok(());
    }

    let data = owned_data(&view, &SCOPE_DISCRIMINATOR)?;
    let stored = Scope::parse(&data).map_err(|_| RegistryError::InvalidScope)?;

    if stored.header.enforcement().map_err(|_| RegistryError::InvalidScope)? == Enforcement::Unenforced {
        return Ok(());
    }

    require!(
        stored.header.guards().map_err(|_| RegistryError::InvalidScope)?.is_empty(),
        RegistryError::ScopeGuardUnavailable
    );

    scope::check(Some(&stored), recipe)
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

    fn refuses(data: &'static [u8], builder: Option<SpecAddress>, supplied: bool) -> bool {
        let built = Built { instructions: alloc::vec![registry_call(data)], builder, supplied };

        refuse_registry_instructions(&built).is_err()
    }

    /// Only a static recipe or the registry's own builder emits a registry instruction, and only an
    /// administration call. So no build runs `execute` again.
    #[test]
    fn only_a_trusted_build_emits_an_administration_call() {
        use crate::instruction as registry;

        let registry_builder = Some(spec_address(&crate::ID));
        let other_builder = Some(SpecAddress([7; 32]));

        assert!(!refuses(registry::Approve::DISCRIMINATOR, None, false));
        assert!(!refuses(registry::Approve::DISCRIMINATOR, registry_builder, false));
        assert!(refuses(registry::Approve::DISCRIMINATOR, other_builder, false));
        assert!(refuses(registry::Approve::DISCRIMINATOR, None, true));

        for data in [
            registry::Execute::DISCRIMINATOR,
            registry::BuildAdminV1::DISCRIMINATOR,
            registry::EndIntent::DISCRIMINATOR,
        ] {
            assert!(refuses(data, None, false));
            assert!(refuses(data, registry_builder, false));
        }
    }
}
