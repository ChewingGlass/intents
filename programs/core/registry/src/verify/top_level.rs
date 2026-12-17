//! `begin_intent`: proves in the transaction that its segment is what the implementation builds for
//! the intent, guarded by its postconditions, so a signer needs only the transaction bytes. It writes
//! the guards to the fee payer's intent scratch account, and `end_intent` after the span evaluates
//! them ([`super::guards`]). [`super::position`] gives where the segment is.
//!
//! The accounts are the instructions sysvar, the fee payer, the rent payer, the two indexes, the
//! two version accounts, the fee payer's scratch account, the System program, every account of the
//! implementation's account table in order, for a program recipe the accounts of the builder's last
//! `MoreAccounts` round, then the guarded accounts.
//!
//! The data is [`BeginIntentArgs`]. A static recipe holds no builder roles, because `begin_intent`
//! builds its instructions itself. A remote recipe holds the roles that its endpoint stated, and
//! [`super::remote_recipe`] checks what holds for any instructions.
//!
//! The outputs and the counts of the layout are what a signer reads to render the message and to
//! find the segment, so `begin_intent` refuses any that differ from what it derives. An intent
//! output also needs its output intent ([`super::nested`]), whose accounts end the accounts.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_spec::IntentOptions;

use crate::error::RegistryError;
use crate::instructions::{BeginIntent, BeginIntentArgs};
use crate::intent_args::AccountCount;
use crate::state::scratch::{NewScratch, PdaScratch, ScratchContents};
use crate::verify::chain::PassedAccounts;
use crate::verify::guards::{check_guarded, SegmentGuards};
use crate::verify::nested::{NestedIntentAccounts, UncheckedOutputs};
use crate::verify::position::{self, BuiltSpan};
use crate::verify::program_recipe::BuilderApproval;
use crate::verify::registry::{ApprovedRecipe, ApprovedVersions, StatedBumps};
use crate::verify::roles::CheckedRoles;
use crate::verify::span::{SpanCheck, SpanKind, SpanPayers};
use crate::verify::stated::StatedText;
use crate::verify::{check_options, check_unexpired, resolve, signer_inputs, PayerAddresses};

pub fn begin_intent(
    accounts: &BeginIntent,
    scratch_bump: u8,
    passed: &[AccountView],
    args: BeginIntentArgs<'_>,
) -> Result<()> {
    let nested = NestedIntentAccounts::split(passed, args.nested, args.builder_program_data, None)?;
    position::check_top_level(&accounts.instructions)?;
    check_unexpired(args.layout.expires_at)?;

    let versions = ApprovedVersions::load(accounts.versions())?;
    let payers = PayerAddresses::of(accounts.fee_payer.address(), accounts.rent_payer.address());
    let bumps = StatedBumps { implementation: args.bumps, builder: args.builder_bumps };
    let ApprovedRecipe { mut recipe, pin } = versions.recipe(args.intent, payers.borrow(), bumps)?;
    let options = check_options(&recipe)?;

    let own = OwnAccounts::split(nested.own, args.layout.guarded_accounts)?;
    let chain = PassedAccounts::borrow(own.chain)?;
    resolve(&mut recipe, &chain)?;

    let segment = TopLevelSegment { accounts, args: &args, options, recipe: &recipe, guarded: own.guarded };
    let approval = BuilderApproval { pin, program_data: nested.program_data };
    let guards = segment.check(&chain, approval, &nested.stated_build)?;
    nested.check_stated(&recipe, StatedText::Skipped)?;
    nested.check_output_intents(&recipe, args.outputs, &[], UncheckedOutputs::Allowed)?;

    // The System program writes the fee payer, which the implementation's table can hold.
    drop(chain);

    guards.map_or(Ok(()), |guards| write_guards(accounts, scratch_bump, &guards))
}

/// The accounts that `begin_intent` reads for its own intent: the implementation's table and a
/// builder's last round, then the guarded accounts.
struct OwnAccounts<'a> {
    chain: &'a [AccountView],
    guarded: &'a [AccountView],
}

impl<'a> OwnAccounts<'a> {
    fn split(own: &'a [AccountView], guarded: AccountCount) -> Result<Self> {
        let chain_len = own.len().checked_sub(guarded.count()).ok_or(RegistryError::WrongGuardedAccounts)?;
        let (chain, guarded) = own.split_at(chain_len);

        Ok(Self { chain, guarded })
    }
}

/// The built instructions after `begin_intent`, and what they are checked against.
struct TopLevelSegment<'v, 'a> {
    accounts: &'v BeginIntent,
    args: &'v BeginIntentArgs<'v>,
    options: IntentOptions,
    recipe: &'v Recipe<'a>,
    guarded: &'v [AccountView],
}

impl TopLevelSegment<'_, '_> {
    /// The guards of the segment once it is what the recipe builds, or `None` when the intent turns
    /// its assertions off.
    fn check(
        &self,
        chain: &PassedAccounts<'_>,
        approval: BuilderApproval<'_>,
        stated_build: &[u8],
    ) -> Result<Option<Vec<u8>>> {
        let built = self.built()?;
        let signer_inputs = signer_inputs(self.recipe)?;
        let check = SpanCheck {
            recipe: self.recipe,
            signer_inputs: &signer_inputs,
            chain,
            rent_payer: self.accounts.rent_payer.account(),
            stated_build,
            outputs: self.args.outputs,
            builder_approval: approval,
        };
        let kind = SpanKind::TopLevel { builder_roles: self.args.builder_roles, assertions: self.options.assertions };
        let stated = check.check(built.instructions(), kind)?.stated;

        let payers = SpanPayers::of(self.recipe, &signer_inputs)?;
        let roles = CheckedRoles::check(&built, &payers, stated)?;

        self.guards(&roles, &built)
    }

    /// The built span after `begin_intent`, as long as the layout states. The span check then
    /// requires the length that the implementation or the builder gives.
    fn built(&self) -> Result<BuiltSpan> {
        let sysvar = &self.accounts.instructions;
        let first = position::first_after(sysvar)?;
        require!(self.args.layout.asserted == self.options.assertions, RegistryError::WrongSegmentLayout);

        let scratch = self.options.assertions.then_some(self.accounts.scratch.address());

        BuiltSpan::new(sysvar, first, usize::from(self.args.layout.built), scratch)
    }

    /// The guards that `begin_intent` writes once it releases the accounts that it reads, after it
    /// checks that `end_intent` evaluates them.
    fn guards(&self, roles: &CheckedRoles, built: &BuiltSpan) -> Result<Option<Vec<u8>>> {
        let assertions = self.options.assertions;
        check_guarded(self.guarded, roles.named(), self.recipe.payers().fee, assertions)?;

        if !assertions {
            return Ok(None);
        }

        position::check_end(&self.accounts.instructions, built.range().end, self.accounts.scratch.address())?;

        let guards = SegmentGuards {
            recipe: self.recipe,
            outputs: self.args.outputs,
            named: roles.named(),
            guarded: self.guarded,
            rent_cap: self.args.layout.rent_cap,
        };

        guards.snapshot().map(Some)
    }
}

fn write_guards(accounts: &BeginIntent, scratch_bump: u8, guards: &[u8]) -> Result<()> {
    let scratch = NewScratch::Pda(PdaScratch::new(accounts.scratch.account(), scratch_bump));

    scratch.write(accounts.fee_payer.account(), &ScratchContents { guards, text: &[] })
}
