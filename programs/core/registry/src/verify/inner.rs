//! `begin_inner_intent`: the check of instructions that a program runs by CPI as its PDA
//! (`DESIGN.md`, 4.7). Squads calls it from its `verify_intent_v1` hook with a stored transaction's
//! instructions as data, runs them, then calls `end_intent`. The check writes the guards to the
//! scratch account, which is a new account that signs.
//!
//! The remaining accounts are the implementation's table and the builder's last round
//! (`chain_len`), then the guarded accounts, then any other account that the instructions name. The
//! instructions name each account by its index in them ([`IndexedInstructions`]). A static or a
//! program recipe is checked. The caller signs for a PDA, so a built signer must be a payer or a
//! signer input.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{Payers, Recipe};
use intents_guards::Meta;
use intents_spec::builder::{IndexedInstruction, IndexedInstructions};
use intents_spec::{AccountRole, Address as SpecAddress};

use crate::error::RegistryError;
use crate::instructions::{BeginInnerIntent, BeginInnerIntentArgs};
use crate::state::fresh::FreshAccount;
use crate::state::scratch::NewScratch;
use crate::state::spec_address;
use crate::verify::chain::PassedAccounts;
use crate::verify::guards::{check_guarded, SegmentGuards};
use crate::verify::nested::NestedIntentAccounts;
use crate::verify::program_recipe::BuilderApproval;
use crate::verify::registry::{ApprovedRecipe, ApprovedVersions, StatedBumps};
use crate::verify::span::{self, SpanCheck, SpanInstruction, SpanKind, SpanPayers};
use crate::verify::stated::StatedText;
use crate::verify::{check_unexpired, position, resolve, signer_inputs, PayerAddresses};

/// Checks the intent, then writes its guards to the new scratch account. The scratch account is
/// created after every read, because the System program writes the fee payer, which the
/// implementation's table can hold.
pub fn begin_inner_intent(
    accounts: &BeginInnerIntent,
    passed: &[AccountView],
    args: BeginInnerIntentArgs<'_>,
) -> Result<()> {
    position::check_inner()?;

    let fee_payer = accounts.fee_payer.account();
    let scratch = FreshAccount::of(accounts.scratch.account()).ok_or(RegistryError::ScratchNotNew)?;
    let guards = checked(accounts, passed, &args)?;

    NewScratch(scratch).write(fee_payer, &guards)
}

/// The checks of `begin_inner_intent`, and the guards that it writes. Its own frame: inlined into
/// the handler, the checks overflow the 4 KB frame.
#[inline(never)]
fn checked(accounts: &BeginInnerIntent, passed: &[AccountView], args: &BeginInnerIntentArgs<'_>) -> Result<Vec<u8>> {
    check_unexpired(args.layout.expires_at)?;

    let versions = ApprovedVersions::load(accounts.versions())?;
    let nested = NestedIntentAccounts::split(passed, args.nested, args.builder_program_data, None)?;
    let addresses = PayerAddresses::of(accounts.fee_payer.address(), accounts.rent_payer.address());
    let payers = addresses.borrow();
    let bumps = StatedBumps { implementation: args.bumps, builder: args.builder_bumps };
    let ApprovedRecipe { mut recipe, pin } = versions.recipe(args.intent, payers, bumps)?;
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
    check.check(&parts.span, SpanKind::Inner)?;
    nested.check_stated(&recipe, StatedText::Skipped)?;
    nested.check_output_intents(&recipe, args.outputs, &[], args.unchecked_outputs)?;

    // The guards read the accounts again, and the implementation's table can hold them.
    drop(chain);

    let named = checked_roles(&recipe, &parts, payers, signers)?;
    check_guarded(parts.guarded, &named, payers.fee)?;

    let scratch = spec_address(accounts.scratch.address());
    require!(named.iter().all(|meta| meta.address != scratch), RegistryError::ScratchInSpan);

    let guards = SegmentGuards {
        recipe: &recipe,
        outputs: args.outputs,
        named: &named,
        guarded: parts.guarded,
        rent_cap: args.layout.rent_cap,
    };

    guards.snapshot()
}

/// Each account of the span with the role that the caller runs it with, once each guarded payer
/// sits in a funder slot and each signer is one that the span may hold.
fn checked_roles(
    recipe: &Recipe<'_>,
    parts: &Parts<'_>,
    payers: Payers<'_>,
    signers: Vec<SpecAddress>,
) -> Result<Vec<Meta>> {
    SpanPayers::of(recipe, &signers)?.check_slots(&parts.span)?;

    let allowed: Vec<SpecAddress> = signers.into_iter().chain([*payers.fee, *payers.rent]).collect();
    let named = span::roles(&parts.span);
    check_signers(&named, &allowed)?;

    raise_writes(named, &parts.built, parts.indexed_accounts, payers)
}

/// The caller signs each instruction for a PDA, so an account that a built instruction names as a
/// signer must be in `allowed`. Otherwise a PDA that no postcondition guards could sign.
pub(super) fn check_signers(named: &[Meta], allowed: &[SpecAddress]) -> Result<()> {
    require!(signers_allowed(named, allowed), RegistryError::UnexpectedSigner);

    Ok(())
}

/// Whether every signer of `named` is in `allowed`. `proofs.rs` proves it.
pub(super) fn signers_allowed(named: &[Meta], allowed: &[SpecAddress]) -> bool {
    named.iter().filter(|meta| meta.role.signer()).all(|meta| allowed.contains(&meta.address))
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
