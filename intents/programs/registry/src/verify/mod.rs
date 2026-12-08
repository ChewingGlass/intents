//! `verify_intent`: proves in the transaction that its segment is what the implementation builds for the
//! intent, guarded by its postconditions, so a signer needs only the transaction bytes. It writes the
//! guards to the fee payer's snapshot, and `assert_intent` after the span evaluates them ([`guards`]).
//! [`position`] gives where the segment is.
//!
//! The accounts are the instructions sysvar, the fee payer, the rent payer, the two indexes, the
//! two version accounts, the fee payer's snapshot, the System program, every account of the
//! implementation's account table in order, for a program
//! recipe the accounts of the builder's last `MoreAccounts` round, then the guarded accounts, and
//! for a flow's step, last, the flow's implementation version and its two indexes.
//!
//! The data is the intent in binary form, the builder's role of each account of its instructions
//! for a program recipe, the interface's outputs, the bump of each program address of the implementation,
//! the bumps of a builder's program addresses, and the [`SegmentLayout`]. A static recipe holds
//! no roles, because `verify_intent` builds its instructions itself. A remote recipe holds the roles
//! that its endpoint stated, and [`remote_recipe`] checks what holds for any instructions.
//!
//! The outputs and the counts of the layout are what a signer reads to render the message and to
//! find the segment, so `verify_intent` refuses any that differ from what it derives. An intent
//! output also needs its witness ([`nested`]), whose accounts end the accounts.

mod chain;
mod check;
mod guards;
mod nested;
mod position;
mod program_recipe;
#[cfg(kani)]
mod proofs;
mod registry;
mod remote_recipe;
mod roles;
mod stated;
mod stated_build;
mod static_recipe;
mod witness_flow;

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_engine::{EngineError, Payers, Recipe, Resolution};
use sdp_intents_guards::guarded_addresses;
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{AccountRole, Intent, IntentOptions, RecipeKind};

use crate::error::RegistryError;
use crate::instructions::{VerifyArgs, VerifyIntent};
use crate::state::{snapshot, spec_address, version};
use chain::PassedAccounts;
use guards::SegmentGuards;
use position::BuiltSpan;
use roles::{CheckedRoles, SpanPayers};

pub use check::*;
pub use guards::{assert_guards, assert_intent};
pub use nested::UncheckedOutputs;

/// Where a check's guards wait between the check and their evaluation, as
/// `sdp_intents_spec::verify_args::SnapshotPlace` reads the byte. `Account` is the fee payer's
/// snapshot, which `assert_intent` evaluates. `Returned` is the check's return data, which the
/// calling program passes to `assert_guards`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum GuardPlace {
    Off,
    Account,
    Returned,
}

/// The rent cap, the counts of the accounts and the instructions of the segment, where its guards
/// wait, and the expiry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct SegmentLayout {
    /// The most that the rent payer spends on new accounts in the segment.
    pub rent_cap: u64,
    /// The guarded accounts, which end the accounts of the instruction.
    pub guarded_accounts: u8,
    pub built: u8,
    /// Where the guards wait for `assert_intent`. `verify_intent` takes `Account` when the intent
    /// keeps its assertions, and `Off` when it turns them off.
    pub guards: GuardPlace,
    /// The Unix time after which `verify_intent` refuses to run. The message shows it, so a signer
    /// knows how long the signed transaction can land.
    pub expires_at: u64,
}

pub fn verify_intent(
    accounts: &VerifyIntent,
    snapshot_bump: u8,
    passed: &[AccountView],
    args: VerifyArgs<'_>,
) -> Result<()> {
    let witnesses = nested::Witnesses::split(passed, args.nested)?;
    let passed = witnesses.own;
    let sysvar = &accounts.instructions;
    position::check_top_level(sysvar)?;

    check_unexpired(args.layout.expires_at)?;

    let options = check_options(args.intent)?;

    let interface = accounts.interface_version.document()?;
    let implementation = accounts.implementation_version.document()?;

    let fee_payer = spec_address(accounts.fee_payer.address());
    let rent_payer = spec_address(accounts.rent_payer.address());
    let payers = Payers { fee: &fee_payer, rent: &rent_payer };

    let bumps = StatedBumps { implementation: args.bumps, builder: args.builder_bumps };
    let mut recipe = stated_recipe([&interface, &implementation], args.intent, payers, bumps)?;
    registry::check_indexes(
        &accounts.interface_index,
        &accounts.implementation_index,
        registry::DocumentIds::of(&recipe),
    )?;

    let layout = args.layout;
    let flow_accounts = if args.flow.is_empty() { 0 } else { FLOW_ACCOUNTS };
    let implementation_len = passed
        .len()
        .checked_sub(usize::from(layout.guarded_accounts))
        .and_then(|len| len.checked_sub(flow_accounts))
        .ok_or(RegistryError::WrongGuardedAccounts)?;
    let (implementation, rest) = passed.split_at(implementation_len);
    let (guarded, flow_accounts) = rest.split_at(usize::from(layout.guarded_accounts));
    let blanked = recipe.private_inputs().map_err(refused)?;
    check_flow(args.flow, flow_accounts, args.intent, payers, blanked)?;
    let chain = PassedAccounts::borrow(implementation)?;
    resolve(&mut recipe, &chain)?;

    let signer_inputs = recipe.present_signer_inputs().map_err(refused)?;
    let signer_inputs = signer_inputs.collect::<core::result::Result<Vec<_>, _>>().map_err(refused)?;
    let guarded_payers: Vec<_> =
        [fee_payer, rent_payer].into_iter().filter(|payer| !signer_inputs.contains(payer)).collect();
    let funder_slots = recipe.funder_slots().collect::<core::result::Result<Vec<_>, _>>().map_err(refused)?;
    let span_payers = SpanPayers { fee: payers.fee, guarded: &guarded_payers, slots: &funder_slots };

    let first = position::first_after(sysvar)?;
    let ends = SegmentEnds { options, recipe: &recipe, guarded, layout, first, accounts };

    let guards = ends.verify_span(sysvar, &chain, &args, span_payers, witnesses.stated_build)?;
    witnesses.check_stated(&recipe, stated::StatedText::Skipped)?;
    witnesses.check(&recipe, args.outputs, &[], nested::UncheckedOutputs::Allowed)?;

    // The System program writes the fee payer, which the implementation's table can hold.
    drop(chain);
    let snapshot = snapshot::NewSnapshot::Pda { account: accounts.snapshot.account(), bump: snapshot_bump };

    guards.map_or(Ok(()), |guards| snapshot.write(accounts.fee_payer.account(), &guards))
}

/// What the end of a segment depends on besides its built instructions.
struct SegmentEnds<'v, 'a> {
    options: IntentOptions,
    recipe: &'v Recipe<'a>,
    guarded: &'v [AccountView],
    layout: SegmentLayout,
    /// The position after `verify_intent`, where the built instructions start.
    first: usize,
    accounts: &'v VerifyIntent,
}

impl SegmentEnds<'_, '_> {
    fn verify_span(
        &self,
        sysvar: &SysvarInstructions,
        chain: &PassedAccounts<'_>,
        args: &VerifyArgs<'_>,
        span_payers: SpanPayers<'_>,
        stated_build: &[u8],
    ) -> Result<Option<Vec<u8>>> {
        let recipe = self.recipe;
        require!(!recipe.interface().is_read(), RegistryError::WrongRecipeKind);

        match recipe.implementation().recipe().map_err(|error| refused(error.into()))? {
            RecipeKind::Static => {
                require!(args.builder_roles.is_empty(), RegistryError::WrongBuilderRoles);

                require!(static_recipe::outputs(recipe)? == args.outputs, RegistryError::WrongOutputs);

                let built = self.built(sysvar, static_recipe::count(recipe)?)?;
                let compared = static_recipe::compare(recipe, chain, sysvar, built.range())?;
                let roles = CheckedRoles::check(sysvar, &built, span_payers, compared.named)?;

                self.end(sysvar, &roles, args.outputs, &built)
            }
            RecipeKind::Program => {
                let hashed = program_recipe::call(recipe, chain, self.accounts.rent_payer.account(), stated_build)?;
                require!(hashed.outputs == args.outputs, RegistryError::WrongOutputs);

                let built = self.built(sysvar, hashed.num_instructions)?;
                program_recipe::verify(&hashed, sysvar, args.builder_roles, built.range())?;

                let named = position::named(sysvar, built.range(), builder_roles(args.builder_roles)?.into_iter())?;
                let roles = CheckedRoles::check(sysvar, &built, span_payers, named)?;

                self.end(sysvar, &roles, args.outputs, &built)
            }
            // A shielded spend is built by the spender's client, so it is checked as a remote recipe's
            // instructions are: only the programs of `invokesOnly`, and the guards.
            RecipeKind::Remote | RecipeKind::Shielded => {
                require!(self.options.assertions, RegistryError::RemoteNeedsAssertions);
                remote_recipe::check_outputs(recipe, args.outputs)?;

                let built = self.built(sysvar, usize::from(self.layout.built))?;
                remote_recipe::check_programs(recipe, sysvar, built.range())?;

                let named = position::named(sysvar, built.range(), builder_roles(args.builder_roles)?.into_iter())?;
                require!(named.len() == args.builder_roles.len(), RegistryError::WrongBuilderRoles);
                let roles = CheckedRoles::check(sysvar, &built, span_payers, named)?;

                self.end(sysvar, &roles, args.outputs, &built)
            }
            RecipeKind::RemoteTransaction | RecipeKind::Flow | RecipeKind::Read | RecipeKind::RemoteOutputs => {
                Err(RegistryError::WrongRecipeKind.into())
            }
        }
    }

    /// The built span after `verify_intent`. `len` comes from the implementation or the builder,
    /// and the layout must state it.
    fn built(&self, sysvar: &SysvarInstructions, len: usize) -> Result<BuiltSpan> {
        require!(usize::from(self.layout.built) == len, RegistryError::WrongSegmentLayout);
        let place = if self.options.assertions { GuardPlace::Account } else { GuardPlace::Off };
        require!(self.layout.guards == place, RegistryError::WrongSegmentLayout);

        let snapshot = self.options.assertions.then_some(self.accounts.snapshot.address());

        BuiltSpan::new(sysvar, self.first, len, snapshot)
    }

    /// The guards that `verify_intent` writes once it releases the accounts that it reads, after it
    /// checks that `assert_intent` evaluates them. `None` when the intent turns assertions off.
    fn end(
        &self,
        sysvar: &SysvarInstructions,
        roles: &CheckedRoles,
        outputs: &[u8],
        built: &BuiltSpan,
    ) -> Result<Option<Vec<u8>>> {
        let built = built.range();

        if !self.options.assertions {
            require!(self.guarded.is_empty(), RegistryError::WrongGuardedAccounts);

            return Ok(None);
        }

        let fee_payer = self.recipe.payers().fee;
        let expected = guarded_addresses(roles.named().iter().copied(), fee_payer);
        let passed: Vec<_> = self.guarded.iter().map(|view| spec_address(view.address())).collect();
        require!(passed == expected, RegistryError::WrongGuardedAccounts);

        let guards = SegmentGuards {
            recipe: self.recipe,
            outputs,
            named: roles.named(),
            guarded: self.guarded,
            rent_cap: self.layout.rent_cap,
        };
        position::check_assert(sysvar, built.end, self.accounts.snapshot.address())?;

        guards.snapshot().map(Some)
    }
}

fn builder_roles(roles: &[u8]) -> Result<Vec<AccountRole>> {
    roles.iter().map(|role| AccountRole::try_from(*role).map_err(|_| RegistryError::WrongBuilderRoles.into())).collect()
}

/// Refuses after `expires_at`, in Unix seconds.
fn check_unexpired(expires_at: u64) -> Result<()> {
    let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| RegistryError::IntentExpired)?;
    require!(now <= expires_at, RegistryError::IntentExpired);

    Ok(())
}

/// The bumps that the caller states: the implementation's program addresses, then the builder's.
#[derive(Clone, Copy)]
struct StatedBumps<'b> {
    implementation: &'b [u8],
    builder: &'b [u8],
}

/// The recipe of the published `[interface, implementation]` for `intent`, with the stated bumps.
fn stated_recipe<'d>(
    [interface, implementation]: [&'d [u8]; 2],
    intent: &'d [u8],
    payers: Payers<'d>,
    bumps: StatedBumps<'_>,
) -> Result<Recipe<'d>> {
    let mut recipe = Recipe::parse_published(interface, implementation, intent, payers).map_err(refused)?;
    recipe.state_bumps(bumps.implementation).map_err(refused)?;
    recipe.state_builder_bumps(bumps.builder).map_err(refused)?;

    Ok(recipe)
}

fn check_options(intent: &[u8]) -> Result<IntentOptions> {
    let options = Intent::parse(intent).and_then(|intent| intent.options()).map_err(|error| refused(error.into()))?;
    require!(options.verify_intent, RegistryError::VerificationOff);

    Ok(options)
}

/// The accounts of a flow context: the flow's implementation version, then its interface's and its
/// implementation's indexes.
const FLOW_ACCOUNTS: usize = 3;

/// A flow context is a step's position and the flow's intent. The flow's implementation version
/// and its indexes are the last accounts, and the flow must name this intent as its step at that
/// position, with the inputs that it binds. A version account that the registry owns holds the
/// document of its id, so matching the flow intent's id is enough. The flow's implementation must
/// be approved, as a step's is: a step of an unapproved flow runs only what that flow binds.
/// `blanked` is the step's private inputs, which its intent holds blanked.
fn check_flow(
    flow: &[u8],
    flow_accounts: &[AccountView],
    intent: &[u8],
    payers: Payers<'_>,
    blanked: u64,
) -> Result<()> {
    let Some((&position, flow_intent)) = flow.split_first() else { return Ok(()) };
    let [version_account, interface_index, implementation_index] =
        flow_accounts.first_chunk::<FLOW_ACCOUNTS>().ok_or(RegistryError::WrongAccount)?;
    let flow_intent = Intent::parse(flow_intent).map_err(|error| refused(error.into()))?;
    let data = version::load(version_account, DocumentKind::Implementation)?;
    let flow = sdp_intents_spec::Implementation::parse_published(version::document(&data)?)
        .map_err(|error| refused(error.into()))?;
    let ids = registry::DocumentIds {
        interface: flow_intent.interface(),
        implementation: flow_intent.implementation(),
        implements: flow.implements(),
    };
    registry::check_passed_indexes(interface_index, implementation_index, ids)?;

    let binding = sdp_intents_spec::StepBinding {
        flow,
        flow_intent,
        step: position & !sdp_intents_spec::RECOVERY_BIT,
        recovery: position & sdp_intents_spec::RECOVERY_BIT != 0,
        fee_payer: payers.fee,
        rent_payer: payers.rent,
        blanked,
    };
    let step_intent = Intent::parse(intent).map_err(|error| refused(error.into()))?;

    sdp_intents_spec::check_step_binding(&binding, &step_intent).map_err(|_| RegistryError::NotTheFlowStep.into())
}

/// One `resolve` completes, because every account is in the instruction. Each resolved address
/// must be the account at its place in the implementation's table.
fn resolve(recipe: &mut Recipe<'_>, chain: &PassedAccounts<'_>) -> Result<()> {
    if let Resolution::Missing(_) = recipe.resolve(chain).map_err(refused)? {
        return Err(RegistryError::WrongRecipeAccount.into());
    }

    let table_len = recipe.implementation().accounts().map_err(|error| refused(error.into()))?.len();
    let program_recipe =
        recipe.implementation().recipe().map_err(|error| refused(error.into()))? == RecipeKind::Program;
    let passed = chain.views.len();

    require!(passed == table_len || (program_recipe && passed > table_len), RegistryError::WrongRecipeAccount);

    let matches = (0u8..)
        .zip(chain.views.iter().take(table_len))
        .all(|(account, view)| recipe.address(account).is_some_and(|address| view.address().as_ref() == address.0));

    require!(matches, RegistryError::WrongRecipeAccount);

    Ok(())
}

/// The engine's reason goes to the log, and the instruction fails with `RecipeRefused`.
pub(crate) fn refused(error: EngineError) -> anchor_lang::Error {
    msg!("verify_intent: {}", error);

    RegistryError::RecipeRefused.into()
}
