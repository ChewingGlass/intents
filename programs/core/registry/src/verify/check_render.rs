//! `check_render_v1`: a verifier passes the one `execute` call that the owner's text covers, and the
//! registry renders the text of that call and compares it. It calls no builder of a step, writes no
//! account, sets no return data and checks no signature. `execute` checks the builds, the signer
//! flags and the postconditions when the call runs.
//!
//! Under [`TextChecks::WithItsExecute`] the caller runs that `execute` later in the transaction. The
//! text then prints each account of a step's table from the passed account, and the step skips the
//! checks that `execute` runs again on the same bytes. The approval and every rule that only the
//! text checks hold under both values. The text is the same under both values for each request
//! that [`TextChecks::Everything`] accepts.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use anchor_lang::prelude::*;
use anchor_lang::{wincode, BORSH_CONFIG};
use intents_engine::Recipe;
use intents_render::{BundleText, RelayLine};
use intents_spec::registry::checks::MAX_CHECKED_TEXT_LEN;
use intents_spec::registry::EXECUTE;
use intents_spec::{Address as SpecAddress, Runs};

use crate::error::RegistryError;
use crate::instructions::{BundleForm, CheckRenderArgs, ExecuteArgs, StepArgs, TextChecks, OWN_SCOPE};
use crate::state::index::ReleaseCutoff;
use crate::state::scope::ScopeAccount;
use crate::state::spec_address;
use crate::verify::build::StepBuild;
use crate::verify::chain::PassedAccounts;
use crate::verify::chained::{ChainedInputs, ChainedMask, MeasuredOutput, SourceOutput, UnspentOutputs};
use crate::verify::nested::{self, NestedRules};
use crate::verify::registry::{present_signers, ApprovedRecipe, RecipeInputs};
use crate::verify::scope::{self, LabelBook, OwnScope};
use crate::verify::step::{check_signer_inputs, LoadedStep, Lookup};
use crate::verify::text::{self, StepPart};
use crate::verify::{collect_sized, span};

pub fn check_render(passed: &[AccountView], args: &CheckRenderArgs<'_>) -> Result<()> {
    let call = ExecuteCall::parse(passed, args.calls)?;
    let execute = call.args()?;
    let lookup = call.lookup()?;

    let slot = execute.principal.ok_or(RegistryError::WrongAccount)?;
    let declared = slot.of(lookup.remaining).ok_or(RegistryError::WrongStepAccounts)?;
    require!(*declared.address() == args.principal, RegistryError::WrongAccount);
    require!((args.form == BundleForm::FeeOnly) == execute.steps.is_empty(), RegistryError::WrongBundleForm);

    let principal = spec_address(&args.principal);
    let own_scope = *OWN_SCOPE.of(lookup.remaining).ok_or(RegistryError::ScopeMissing)?;
    let binding = scope::binding(OwnScope::stated(&principal, own_scope)?, |address| lookup.view(address))?;
    let governing = binding.governing()?;
    let window = text::window(execute.issued_at, execute.expires_at, governing.maximum_age()?)?;
    let bundle = RenderedBundle {
        passed,
        lookup: &lookup,
        scope: governing.scope(),
        cutoff: governing.cutoff(),
        principal: &principal,
        own_scope: governing.own_scope(),
        book: execute.book.as_ref(),
        checks: args.checks,
    };
    let mut measured = UnspentOutputs::new(&execute.steps);
    let mut text = Vec::with_capacity(MAX_CHECKED_TEXT_LEN);
    let mut written = BundleText::start(execute.steps.len());
    for (position, step) in execute.steps.iter().enumerate() {
        bundle.step(position, step, &mut measured, &mut written, &mut text)?;
    }

    let fee_payer = spec_address(lookup.fee_payer.address());
    let relay = execute.relay_fee.map(|lamports| RelayLine { lamports, recipient: &fee_payer });

    text::hand_back(written, text, relay, window)
}

/// The one call of `calls`, which must be the registry's `execute`, with each account looked up.
struct ExecuteCall<'a> {
    data: &'a [u8],
    accounts: Vec<AccountView>,
}

impl<'a> ExecuteCall<'a> {
    fn parse(passed: &[AccountView], calls: &'a [u8]) -> Result<Self> {
        let calls = span::indexed(calls)?;
        let [call] = calls.as_slice() else { return Err(RegistryError::WrongInstruction.into()) };

        let program = call.program.of(passed).ok_or(RegistryError::WrongInstruction)?;
        require!(*program.address() == crate::ID && call.data.starts_with(&EXECUTE), RegistryError::WrongInstruction);

        let account = |meta: &intents_spec::builder::IndexedMetaV1| {
            meta.account.of(passed).copied().ok_or(RegistryError::WrongInstruction)
        };

        Ok(Self { data: call.data, accounts: collect_sized(call.accounts.iter().map(account))? })
    }

    /// The arguments, read with the decoder that `execute` uses.
    fn args(&self) -> Result<ExecuteArgs<'a>> {
        let body = self.data.get(EXECUTE.len()..).ok_or(RegistryError::WrongInstruction)?;

        Ok(wincode::config::deserialize_exact(body, BORSH_CONFIG).map_err(|_| RegistryError::WrongInstruction)?)
    }

    /// The first three accounts are the fixed accounts of `execute`, and the rest are its
    /// remaining accounts.
    fn lookup(&self) -> Result<Lookup<'_>> {
        let [fee_payer, rent_payer, system_program, remaining @ ..] = self.accounts.as_slice() else {
            return Err(RegistryError::WrongInstruction.into());
        };

        Ok(Lookup { fee_payer: *fee_payer, rent_payer: *rent_payer, system_program: *system_program, remaining })
    }
}

/// What every step of the bundle renders with.
struct RenderedBundle<'b> {
    passed: &'b [AccountView],
    lookup: &'b Lookup<'b>,
    scope: &'b ScopeAccount,
    cutoff: ReleaseCutoff,
    principal: &'b SpecAddress,
    own_scope: AccountView,
    book: Option<&'b Address>,
    checks: TextChecks,
}

impl RenderedBundle<'_> {
    fn book(&self) -> LabelBook<'_> {
        LabelBook { owner: self.principal, own_scope: self.own_scope, book: self.book, accounts: self.passed }
    }

    /// The step's text, once it is approved, unpaused and allowed by the scope, and each signer input
    /// is the principal or a new account. No amount of `measured` is known yet, so no check of
    /// `applies` reads a chained input here. `execute` runs each one at the measured amount.
    #[inline(never)]
    fn step(
        &self,
        position: usize,
        step: &StepArgs<'_>,
        measured: &mut UnspentOutputs<'_, ()>,
        written: &mut BundleText,
        text: &mut Vec<u8>,
    ) -> Result<()> {
        let chained_inputs = measured.take(step)?;
        chained_inputs.check_stated(step.intent)?;

        let core = step.core();
        let passed = self.lookup.step_accounts(step.accounts)?;
        let loaded = LoadedStep::load(&passed, &core)?;
        let payers = self.lookup.payers();
        let unmeasured = ChainedMask::of(step)?;
        let mut slot = None;
        let inputs = RecipeInputs::of(&core, payers.borrow(), unmeasured);
        let approved = loaded.recipe(&mut slot, inputs, Runs::Execute, &self.cutoff)?;
        let recipe = self.with_table(approved, loaded.chain, &chained_inputs, step.outputs)?;

        let signers = present_signers(recipe)?;
        check_signer_inputs(&signers, &[*self.principal], |address| self.lookup.view(address))?;
        let book = self.book();
        scope::check(self.scope, recipe, unmeasured, &book)?;

        let read_outputs = measured.read_outputs(position).into_iter();
        let source = |output| SourceOutput::of(recipe, step.outputs, output).map(MeasuredOutput::unmeasured);
        measured.add(read_outputs.map(source).collect::<Result<_>>()?);

        let nested = &loaded.accounts.nested;
        let nested =
            nested::check(recipe, step.outputs, nested, NestedRules::Rendered(self.scope, book), &self.cutoff)?;

        let part = StepPart {
            recipe,
            nested: &nested,
            outputs: step.outputs,
            chained: &chained_inputs.texts(),
            book: self.book,
            principal: self.principal,
            text_accounts: self.passed,
        };

        let principal_pays = spec_address(self.lookup.rent_payer.address()) == *self.principal;

        part.write(written, text, NonZeroU64::new(step.rent_cap).filter(|_| principal_pays))
    }

    /// The step's recipe with each account of its table. `Everything` derives each account, compares
    /// it with the passed account, and checks the step's build and sinks. `WithItsExecute` takes the
    /// passed accounts, because its `execute` runs those checks.
    fn with_table<'d>(
        &self,
        approved: ApprovedRecipe<'d>,
        chain: &'d [AccountView],
        chained_inputs: &ChainedInputs<()>,
        outputs: &[u8],
    ) -> Result<&'d Recipe<'d>> {
        match self.checks {
            TextChecks::Everything => {
                let recipe = approved.resolve(&PassedAccounts::borrow(chain)?)?.into_recipe();
                StepBuild::of(recipe)?;
                chained_inputs.check_sinks(recipe, outputs)?;

                Ok(recipe)
            }
            TextChecks::WithItsExecute => approved.take_passed_accounts(chain),
        }
    }
}
