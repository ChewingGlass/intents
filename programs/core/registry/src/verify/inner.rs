//! `begin_inner_intent`: `begin_intent` for instructions that a program runs by CPI (`DESIGN.md`,
//! 4.7). A program that signs for a PDA calls `begin_inner_intent` with the instructions as data,
//! runs them, then calls `end_intent`. The check writes the guards and the intent's part of the text
//! to the intent scratch account, so the calling program can verify its owner's signature of the
//! text. The registry verifies no signature.
//!
//! The remaining accounts are the implementation's table and the builder's last round
//! (`chain_len`), then the guarded accounts, then any other account that the instructions or the
//! text name, such as the amount mints and the implementation's publisher. The instructions name
//! each account by its index in them ([`IndexedInstructions`]). A static or a program recipe is
//! checked. The caller signs for a PDA, so a built signer must be a payer, a signer input, or an
//! account that the builder creates.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{Payers, Recipe};
use intents_guards::Meta;
use intents_inner_intent::FreshAccount;
use intents_spec::builder::{IndexedInstruction, IndexedInstructions};
use intents_spec::registry::scope::{GuardTarget, Scope, GUARD_SCRATCH, SCOPE_DISCRIMINATOR};
use intents_spec::{AccountRole, Address as SpecAddress};
use pinocchio::account::Ref;

use crate::error::RegistryError;
use crate::instructions::{BeginInnerIntent, BeginInnerIntentArgs};
use crate::state::scratch::{scratch_address, NewScratch, PdaScratch, ScratchContents};
use crate::state::{owned_data, spec_address};
use crate::verify::chain::PassedAccounts;
use crate::verify::guards::{check_guarded, SegmentGuards};
use crate::verify::inner_text::render_part;
use crate::verify::nested::{NestedIntentAccounts, SignedText};
use crate::verify::program_recipe::BuilderApproval;
use crate::verify::registry::{ApprovedRecipe, ApprovedVersions, StatedBumps};
use crate::verify::scope_guard::{GuardInputs, GuardSpan, GuardStart};
use crate::verify::span::{self, SpanCheck, SpanInstruction, SpanKind, SpanPayers};
use crate::verify::{check_options, check_unexpired, position, resolve, signer_inputs, PayerAddresses};

/// Checks the intent, renders its part of the text, then writes both to the new scratch account.
/// The scratch account is created after every read, because the System program writes the fee
/// payer, which the implementation's table can hold.
pub fn begin_inner_intent(
    accounts: &BeginInnerIntent,
    passed: &[AccountView],
    args: BeginInnerIntentArgs<'_>,
) -> Result<()> {
    position::check_inner()?;

    if args.unchecked_outputs.previews() {
        return preview(accounts, passed, &args);
    }

    let fee_payer = accounts.fee_payer.account();
    let scratch = new_scratch(accounts.scratch.account(), fee_payer)?;
    let part = checked_part(accounts, passed, &args)?;
    scratch.write(fee_payer, &ScratchContents { guards: &part.scratch_guards(), text: part.text.as_bytes() })?;

    part.scope_guard.map_or(Ok(()), |guard| guard.begin(accounts.scratch.account()))
}

/// Returns the text that `begin_inner_intent` would write, and writes no account.
fn preview(accounts: &BeginInnerIntent, passed: &[AccountView], args: &BeginInnerIntentArgs<'_>) -> Result<()> {
    let part = checked_part(accounts, passed, args)?;
    require!(part.text.len() <= pinocchio::cpi::MAX_RETURN_DATA, RegistryError::BadMessage);
    pinocchio::cpi::set_return_data(part.text.as_bytes());

    Ok(())
}

/// A scratch account that signs is a new account, such as a Squads transaction's binding signer,
/// and any other is the fee payer's PDA.
fn new_scratch<'v>(scratch: &'v AccountView, fee_payer: &AccountView) -> Result<NewScratch<'v>> {
    if scratch.is_signer() {
        return Ok(NewScratch::Fresh(FreshAccount::of(scratch).ok_or(RegistryError::ScratchNotNew)?));
    }

    let (address, bump) = scratch_address(fee_payer.address())?;
    require!(*scratch.address() == address, RegistryError::WrongAccount);

    Ok(NewScratch::Pda(PdaScratch::new(scratch, bump)))
}

/// The intent's part of the text, the assertions that the check writes, and the scope's guard.
struct CheckedPart<'a> {
    text: String,
    assertions: Option<Vec<u8>>,
    scope_guard: Option<Box<GuardStart<'a>>>,
}

impl CheckedPart<'_> {
    /// The scope guard's receipt when the scope has a guard, then the assertions.
    fn scratch_guards(&self) -> Cow<'_, [u8]> {
        let assertions = self.assertions.as_deref().unwrap_or_default();

        match &self.scope_guard {
            Some(guard) => Cow::Owned([&GUARD_SCRATCH[..], bytemuck::bytes_of(&guard.receipt), assertions].concat()),
            None => Cow::Borrowed(assertions),
        }
    }
}

/// The remaining accounts, and the scope account that ends them when the signed text names one.
struct ScopeAccounts<'a> {
    passed: &'a [AccountView],
    scope: Option<&'a AccountView>,
    data: Option<Ref<'a, [u8]>>,
}

impl<'a> ScopeAccounts<'a> {
    fn split(passed: &'a [AccountView], scope: Option<Address>) -> Result<Self> {
        let Some(address) = scope else { return Ok(Self { passed, scope: None, data: None }) };
        let (scope, passed) = passed.split_last().ok_or(RegistryError::InvalidScope)?;
        require!(scope.address() == &address, RegistryError::InvalidScope);

        Ok(Self { passed, scope: Some(scope), data: Some(owned_data(scope, &SCOPE_DISCRIMINATOR)?) })
    }

    fn parse(&self) -> Result<Option<Scope<'_>>> {
        Ok(self.data.as_deref().map(Scope::parse).transpose().map_err(|_| RegistryError::InvalidScope)?)
    }
}

fn guard_target(scope: Option<&Scope<'_>>) -> Result<Option<GuardTarget>> {
    let target = scope.map(|scope| scope.header.guard()).transpose().map_err(|_| RegistryError::InvalidScope)?;

    Ok(target.flatten())
}

/// Its own frame, as [`checked`] has: inlined into the handler, the check and the text overflow the
/// 4 KB frame.
#[inline(never)]
fn checked_part<'a>(
    accounts: &BeginInnerIntent,
    passed: &'a [AccountView],
    args: &BeginInnerIntentArgs<'_>,
) -> Result<CheckedPart<'a>> {
    let versions = ApprovedVersions::load(accounts.versions())?;
    let signed = args.unchecked_outputs.signed_text();
    let scoped = ScopeAccounts::split(passed, signed.as_ref().and_then(|signed| signed.scope))?;
    let scope = scoped.parse()?;
    let guard = GuardSpan::split(scoped.passed, guard_target(scope.as_ref())?, scoped.scope, signed.as_ref())?;
    let nested = NestedIntentAccounts::split(guard.remaining, args.nested, args.builder_program_data, scope.as_ref())?;

    let payers = PayerAddresses::of(accounts.fee_payer.address(), accounts.rent_payer.address());
    let Checked { recipe, assertions, tracked } =
        checked(&nested, args, &versions, payers.borrow(), accounts, guard.inputs())?;
    super::scope::check(scope.as_ref(), &recipe)?;
    let outflow = signed.as_ref().and_then(|signed| signed.declared_outflow);
    let scope_guard = guard.start(&recipe, args.intent, outflow, tracked)?;

    let text = render_part(&recipe, &nested, args, scope.as_ref(), payers.borrow().rent)?;

    Ok(CheckedPart { text, assertions, scope_guard })
}

/// The recipe that a check resolved, the assertions that it writes or `None` when the intent turns
/// them off, and the accounts that the scope guard tracks.
struct Checked<'d> {
    recipe: Recipe<'d>,
    assertions: Option<Vec<u8>>,
    tracked: Option<Vec<AccountView>>,
}

/// The checks of `begin_inner_intent`, and the recipe that they resolved.
#[inline(never)]
fn checked<'d>(
    nested: &NestedIntentAccounts<'_>,
    args: &BeginInnerIntentArgs<'d>,
    versions: &'d ApprovedVersions<'_>,
    payers: Payers<'d>,
    accounts: &BeginInnerIntent,
    guard: Option<&GuardInputs<'_>>,
) -> Result<Checked<'d>> {
    check_unexpired(args.layout.expires_at)?;

    let bumps = StatedBumps { implementation: args.bumps, builder: args.builder_bumps };
    let ApprovedRecipe { mut recipe, pin } = versions.recipe(args.intent, payers, bumps)?;
    let options = check_options(&recipe)?;
    require!(args.layout.asserted == options.assertions, RegistryError::WrongSegmentLayout);
    let parts = parts(nested.own, args)?;
    let chain = PassedAccounts::borrow(parts.chain)?;
    resolve(&mut recipe, &chain)?;

    let signers = signer_inputs(&recipe)?;
    let check = SpanCheck {
        recipe: &recipe,
        signer_inputs: &signers,
        chain: &chain,
        rent_payer: accounts.rent_payer.account(),
        stated_build: &nested.stated_build,
        outputs: args.outputs,
        builder_approval: BuilderApproval { pin, program_data: nested.program_data },
    };
    let builder_signers = check.check(&parts.span, SpanKind::Inner)?.builder_signers;

    // The guards read the accounts again, and the implementation's table can hold them.
    drop(chain);

    let signed = args.unchecked_outputs.signed_text();
    check_signed_text_payers(signed.as_ref(), payers, &signers, &parts.span, options.assertions)?;
    let named = checked_roles(&recipe, &parts, payers, signers, builder_signers)?;
    check_guarded(parts.guarded, &named, payers.fee, options.assertions)?;

    let scratch = spec_address(accounts.scratch.address());
    require!(named.iter().all(|meta| meta.address != scratch), RegistryError::ScratchInSpan);

    let preview = args.unchecked_outputs.previews();
    let guards = SegmentGuards {
        recipe: &recipe,
        outputs: args.outputs,
        named: &named,
        guarded: parts.guarded,
        rent_cap: args.layout.rent_cap,
    };
    let assertions = (options.assertions && !preview).then(|| guards.snapshot()).transpose()?;
    let tracked = guard
        .filter(|_| !preview)
        .map(|guard| guard.tracked(&named, parts.indexed_accounts, payers.fee))
        .transpose()?;

    Ok(Checked { recipe, assertions, tracked })
}

/// The label owner signs the text, so neither payer may be a signer input that the label owner is
/// not, and a span that spends rent must write guards that bound it.
fn check_signed_text_payers(
    signed: Option<&SignedText>,
    payers: Payers<'_>,
    signers: &[SpecAddress],
    span: &[SpanInstruction<'_>],
    assertions: bool,
) -> Result<()> {
    let Some(signed) = signed else { return Ok(()) };
    let label_owner = spec_address(&signed.label_owner);
    require!(!signers.contains(payers.fee), RegistryError::UnexpectedSigner);
    require!(payers.rent == &label_owner || !signers.contains(payers.rent), RegistryError::UnexpectedSigner);

    let spends_rent = span.iter().any(|instruction| instruction.names(payers.rent));
    require!(!spends_rent || assertions, RegistryError::WrongSegmentLayout);

    Ok(())
}

/// Each account of the span with the role that the caller runs it with, once each guarded payer
/// sits in a funder slot and each signer is one that the span may hold.
fn checked_roles(
    recipe: &Recipe<'_>,
    parts: &Parts<'_>,
    payers: Payers<'_>,
    signers: Vec<SpecAddress>,
    builder_signers: Vec<SpecAddress>,
) -> Result<Vec<Meta>> {
    SpanPayers::of(recipe, &signers)?.check_slots(&parts.span)?;

    let allowed: Vec<SpecAddress> =
        signers.into_iter().chain([*payers.fee, *payers.rent]).chain(builder_signers).collect();
    let named = span::roles(&parts.span);
    check_signers(&named, &allowed)?;

    raise_writes(named, &parts.built, parts.indexed_accounts, payers)
}

/// The caller signs each instruction for a PDA, so an account that a built instruction names as a
/// signer must be a payer, a signer input, or an account that the builder creates. Otherwise a PDA
/// that no postcondition guards could sign.
fn check_signers(named: &[Meta], allowed: &[SpecAddress]) -> Result<()> {
    named.iter().filter(|meta| meta.role.signer()).try_for_each(|meta| {
        require!(allowed.contains(&meta.address), RegistryError::UnexpectedSigner);

        Ok(())
    })
}

/// Each account with the role that the instructions run with. The caller passes an account
/// writable when it runs the instructions with that account writable, as Squads does for every
/// account that the stored message makes writable. So a write that the caller raises is guarded as
/// if the instructions named it writable. A payer is writable to pay, and is not raised.
fn raise_writes(
    named: Vec<Meta>,
    built: &[IndexedInstruction<'_>],
    passed: &[AccountView],
    payers: Payers<'_>,
) -> Result<Vec<Meta>> {
    let views = built.iter().flat_map(|instruction| instruction.accounts).map(|meta| meta.account.of(passed));

    named
        .into_iter()
        .zip(views)
        .map(|(meta, view)| {
            let view = view.ok_or(RegistryError::WrongInstruction)?;
            let payer = meta.address == *payers.fee || meta.address == *payers.rent;

            match view.is_writable() && !payer {
                true => Ok(Meta { address: meta.address, role: meta.role.union(AccountRole::Writable) }),
                false => Ok(meta),
            }
        })
        .collect()
}

/// The accounts and the built instructions of a check, as indexes and with each index looked up.
struct Parts<'v> {
    indexed_accounts: &'v [AccountView],
    chain: &'v [AccountView],
    guarded: &'v [AccountView],
    built: Vec<IndexedInstruction<'v>>,
    span: Vec<SpanInstruction<'v>>,
}

fn parts<'v>(passed: &'v [AccountView], args: &BeginInnerIntentArgs<'v>) -> Result<Parts<'v>> {
    let layout = &args.layout;
    let chain_len = args.chain_len.count();
    let guarded_end = chain_len.checked_add(layout.guarded_accounts.count()).ok_or(ProgramError::ArithmeticOverflow)?;
    let built = IndexedInstructions::parse(args.instructions)
        .map_err(|_| RegistryError::WrongInstruction)?
        .collect::<core::result::Result<Vec<_>, _>>()
        .map_err(|_| RegistryError::WrongInstruction)?;
    require!(built.len() == usize::from(layout.built), RegistryError::WrongSegmentLayout);

    let span = span::from_indexed(&built, passed)?;
    span::refuse_intent_checks(&span)?;

    Ok(Parts {
        indexed_accounts: passed,
        chain: args.chain_len.first(passed).ok_or(RegistryError::WrongRecipeAccount)?,
        guarded: passed.get(chain_len..guarded_end).ok_or(RegistryError::WrongGuardedAccounts)?,
        built,
        span,
    })
}
