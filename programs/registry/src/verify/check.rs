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

use alloc::borrow::ToOwned;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::vector::vector_rent_block;
use sdp_intents_bunker_text::{MessageAge, MessageWindow};
use sdp_intents_engine::{Chain, Payers, Recipe};
use sdp_intents_guards::{guarded_addresses, Meta};
use sdp_intents_inner_intent::FreshAccount;
use sdp_intents_render::{printable, Name, NameSource, Publisher, RenderError, Values};
use sdp_intents_spec::builder::{IndexedInstruction, IndexedInstructions};
use sdp_intents_spec::labels::{repeats_a_label, Labels, LABELS_SEED, OWN_BOOK_NAME_HASH};
use sdp_intents_spec::scope::{Scope, GUARD_SCRATCH, SCOPE_DISCRIMINATOR};
use sdp_intents_spec::{account_fixed, AccountRole, Address as SpecAddress};

use crate::error::RegistryError;
use crate::instructions::{BeginInnerIntent, BeginInnerIntentArgs};
use crate::state::organization::OrganizationV1;
use crate::state::scratch::{scratch_address, NewScratch, PdaScratch, ScratchContents};
use crate::state::{owned_data, spec_address};
use crate::verify::chain::PassedAccounts;
use crate::verify::guards::SegmentGuards;
use crate::verify::nested::{UncheckedOutputs, Witnesses};
use crate::verify::program_recipe::BuilderApproval;
use crate::verify::registry::{ApprovedRecipe, ApprovedVersions, StatedBumps};
use crate::verify::scope_guard::{GuardInputs, GuardSpan, GuardStart};
use crate::verify::span::{self, SpanCheck, SpanInstruction, SpanKind, SpanPayers};
use crate::verify::stated::StatedText;
use crate::verify::{check_options, check_unexpired, position, refused, resolve, signer_inputs};

/// The accounts and the built instructions of a check, as indexes and with each index looked up.
struct Parts<'v> {
    chain: &'v [AccountView],
    guarded: &'v [AccountView],
    built: Vec<IndexedInstruction<'v>>,
    span: Vec<SpanInstruction<'v>>,
}

/// Checks the intent, renders its part of the text, then writes both to the new scratch account.
/// The scratch account is created after every read, because the System program writes the fee
/// payer, which the implementation's table can hold.
pub fn begin_inner_intent(
    accounts: &BeginInnerIntent,
    passed: &[AccountView],
    args: BeginInnerIntentArgs<'_>,
) -> Result<()> {
    position::check_inner()?;

    let fee_payer = accounts.fee_payer.account();
    require!(fee_payer.is_writable(), RegistryError::FeePayerNotSigner);

    if matches!(args.unchecked_outputs, UncheckedOutputs::PreviewSignedText { .. }) {
        let part = checked_part(accounts, passed, &args)?;
        require!(part.text.len() <= pinocchio::cpi::MAX_RETURN_DATA, RegistryError::BadMessage);
        pinocchio::cpi::set_return_data(part.text.as_bytes());
        return Ok(());
    }

    let scratch = new_scratch(accounts.scratch.account(), fee_payer)?;
    let part = checked_part(accounts, passed, &args)?;
    let assertions = part.guards.as_deref().unwrap_or_default();
    let guard = part.guard.as_ref();
    let guarded;
    let guards = if let Some(guard) = guard {
        guarded = [&GUARD_SCRATCH[..], bytemuck::bytes_of(&guard.receipt), assertions].concat();
        guarded.as_slice()
    } else {
        assertions
    };
    let contents = ScratchContents { guards, text: part.text.as_bytes() };
    scratch.write(fee_payer, &contents)?;

    if let Some(guard) = guard {
        guard.begin(accounts.scratch.account())?;
    }

    Ok(())
}

/// A scratch account that signs is a new account, such as a Squads transaction's binding signer,
/// and any other is the fee payer's PDA.
fn new_scratch<'v>(scratch: &'v AccountView, fee_payer: &AccountView) -> Result<NewScratch<'v>> {
    if scratch.is_signer() {
        return Ok(NewScratch::Fresh(FreshAccount::of(scratch).ok_or(RegistryError::ScratchNotNew)?));
    }

    let (address, bump) = scratch_address(fee_payer.address());
    require!(*scratch.address() == address, RegistryError::WrongAccount);

    Ok(NewScratch::Pda(PdaScratch::new(scratch, bump)))
}

/// The intent's part of the text, and the guards that the check writes.
struct CheckedPart<'a> {
    text: String,
    guards: Option<Vec<u8>>,
    guard: Option<Box<GuardStart<'a>>>,
}

struct ScopeAccounts<'a> {
    passed: &'a [AccountView],
    scope: Option<&'a AccountView>,
}

impl<'a> ScopeAccounts<'a> {
    fn split(passed: &'a [AccountView], scope: Option<Address>) -> Result<Self> {
        let Some(address) = scope else { return Ok(Self { passed, scope: None }) };
        let (scope, passed) = passed.split_last().ok_or(RegistryError::InvalidScope)?;
        require!(scope.address() == &address, RegistryError::InvalidScope);

        Ok(Self { passed, scope: Some(scope) })
    }
}

/// Its own frame, as [`checked`] has: inlined into the handler, the check and the text overflow the
/// 4 KB frame.
#[inline(never)]
fn checked_part<'a>(
    accounts: &BeginInnerIntent,
    passed: &'a [AccountView],
    args: &BeginInnerIntentArgs<'_>,
) -> Result<CheckedPart<'a>> {
    let versions = ApprovedVersions::load([
        &accounts.interface_index,
        &accounts.implementation_index,
        &accounts.interface_version,
        &accounts.implementation_version,
    ])?;
    let signed = args.unchecked_outputs.signed_text();
    let scoped = ScopeAccounts::split(passed, signed.as_ref().and_then(|signed| signed.scope))?;
    let scope_data = scoped.scope.map(|view| owned_data(view, &SCOPE_DISCRIMINATOR)).transpose()?;
    let scope = scope_data.as_deref().map(Scope::parse).transpose().map_err(|_| RegistryError::InvalidScope)?;
    let target =
        scope.as_ref().map(|scope| scope.header.guard()).transpose().map_err(|_| RegistryError::InvalidScope)?;
    let guard = GuardSpan::split(scoped.passed, target.flatten(), scoped.scope, signed.as_ref())?;
    let payers = CheckPayers::from_accounts(accounts);
    let witnesses = Witnesses::split(guard.remaining, args.nested, scope.as_ref())?;
    let payers = payers.borrow();
    let Checked { recipe, guards, tracked } =
        checked(&witnesses, args, &versions, payers, accounts, guard.inputs.as_ref())?;
    super::scope::check(scope.as_ref(), &recipe)?;
    let outflow = signed.as_ref().and_then(|signed| signed.declared_outflow);
    let guard = guard
        .inputs
        .zip(tracked)
        .zip(guard.proof)
        .map(|((guard, tracked), proof)| guard.for_span(&recipe, args.intent, outflow, tracked, proof))
        .transpose()?;

    let text = render_part(&recipe, &witnesses, args, scope.as_ref(), payers.rent)?;

    Ok(CheckedPart { text, guards, guard })
}

#[inline(never)]
fn render_part(
    recipe: &Recipe<'_>,
    witnesses: &Witnesses<'_>,
    args: &BeginInnerIntentArgs<'_>,
    scope: Option<&Scope<'_>>,
    rent_payer: &SpecAddress,
) -> Result<String> {
    let own = witnesses.own;
    let chain = PassedAccounts::borrow(own)?;

    // The signer's labels come first, so that they win over a derived name. They apply to every
    // message of the intent, nested ones included, as the planner renders them.
    let label_owner = args.unchecked_outputs.signed_text().map(|signed| spec_address(&signed.label_owner));
    let labeled: Vec<Name> = book_names(&chain, args.labels.unwrap_or_default(), recipe, label_owner)?
        .into_iter()
        .chain(names(recipe, &chain)?)
        .collect();
    let intents = witnesses.check(recipe, args.outputs, &labeled, args.unchecked_outputs)?;
    let stated_intent = witnesses.check_stated(recipe, StatedText::Rendered { names: &labeled })?;
    let organization = organization_name(own, &recipe.implementation().id().publisher)?;
    let values = Values {
        recipe,
        chain: &chain,
        outputs: args.outputs,
        intents: &intents,
        stated_intent: stated_intent.as_deref(),
        names: &labeled,
        unbound: 0,
    };
    let part = values.message(&organization).map_err(not_rendered)?;

    signed_text(part.text(), args, scope, SignedParts { rent_payer, names: &labeled })
}

/// What a signed text names beyond the intent's part: the rent payer and the signer's labels.
struct SignedParts<'a> {
    rent_payer: &'a SpecAddress,
    names: &'a [Name],
}

impl SignedParts<'_> {
    /// The `Rent:` line, when the label owner pays rent and the check allows some.
    fn rent_block(&self, label_owner: &SpecAddress, rent_cap: u64) -> String {
        match self.rent_payer == label_owner {
            true => {
                let label = self
                    .names
                    .iter()
                    .find(|name| name.address == *label_owner && matches!(name.source, NameSource::SignersBook { .. }))
                    .map(|name| name.label.as_str());

                vector_rent_block(rent_cap, label_owner, label)
            }
            false => String::new(),
        }
    }
}

fn signed_text(
    text: String,
    args: &BeginInnerIntentArgs<'_>,
    scope: Option<&Scope<'_>>,
    parts: SignedParts<'_>,
) -> Result<String> {
    let Some(signed) = args.unchecked_outputs.signed_text() else { return Ok(text) };
    let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| RegistryError::IntentExpired)?;
    let maximum = scope
        .map_or(Ok(MessageAge::DEFAULT), |scope| MessageAge::try_from(scope.header.maximum_age.get()))
        .map_err(|_| RegistryError::InvalidScope)?;
    let window = MessageWindow::new(signed.issued_at, args.layout.expires_at, now, maximum)
        .map_err(|_| RegistryError::IntentExpired)?;

    let rent = parts.rent_block(&spec_address(&signed.label_owner), args.layout.rent_cap);

    Ok(format!("{text}\n\n{rent}{}", window.text()))
}

/// The recipe that a check resolved, and the guards that it writes, or `None` when the intent turns
/// its assertions off.
struct Checked<'d> {
    recipe: Recipe<'d>,
    guards: Option<Vec<u8>>,
    tracked: Option<Vec<AccountView>>,
}

/// The implementation's names. Each address derives here, so each label comes from the approved
/// document.
fn names(recipe: &Recipe<'_>, chain: &PassedAccounts<'_>) -> Result<Vec<Name>> {
    let values = Values::new(recipe, chain);

    values.own_names().map_err(not_rendered)
}

/// The label hints carry the signer's book address and the index of each entry.
fn book_names(
    chain: &PassedAccounts<'_>,
    labels: &[u8],
    recipe: &Recipe<'_>,
    label_owner: Option<SpecAddress>,
) -> Result<Vec<Name>> {
    let Some((book, hints)) = labels.split_first_chunk::<32>() else {
        require!(labels.is_empty(), RegistryError::WrongLabelHint);
        return Ok(Vec::new());
    };

    let (hints, rest) = hints.as_chunks::<2>();
    require!(rest.is_empty(), RegistryError::WrongLabelHint);

    let owner = match label_owner {
        Some(owner) => {
            require!(own_book(&owner).to_bytes() == *book, RegistryError::WrongLabelHint);

            owner
        }
        None => book_owner(book, recipe)?,
    };
    let account = chain.account(&SpecAddress(*book)).ok_or(RegistryError::WrongLabelHint)?;
    let exists = *account.owner == spec_address(&crate::ID);
    require!(exists || hints.is_empty(), RegistryError::WrongLabelHint);

    let entries = match exists {
        true => {
            let labels = Labels::parse(account.data).map_err(|_| RegistryError::WrongAccount)?;
            require!(labels.header.owner == owner, RegistryError::WrongLabelHint);

            labels.entries
        }
        false => Default::default(),
    };
    let hinted = hints
        .iter()
        .map(|hint| {
            let entry = entries.get(usize::from(u16::from_le_bytes(*hint))).ok_or(RegistryError::WrongLabelHint)?;
            let label = entry.label().map_err(|_| RegistryError::WrongAccount)?;

            Ok(Name { address: entry.address, label: label.to_owned(), source: NameSource::SignersBook { owner } })
        })
        .collect::<Result<Vec<_>>>()?;

    let repeated = hinted
        .iter()
        .enumerate()
        .any(|(at, name)| hinted.iter().skip(at.saturating_add(1)).any(|other| other.address == name.address));
    require!(!repeated, RegistryError::WrongLabelHint);
    require!(
        !repeats_a_label(hinted.iter().map(|name| (name.address, name.label.as_str()))),
        RegistryError::LabelTaken
    );

    Ok(hinted)
}

/// The signer input whose own book, the registry's list of the empty name, is at `book`.
fn book_owner(book: &[u8; 32], recipe: &Recipe<'_>) -> Result<SpecAddress> {
    let signers = recipe.present_signer_inputs().map_err(refused)?;

    for signer in signers {
        let signer = signer.map_err(refused)?;
        if own_book(&signer).to_bytes() == *book {
            return Ok(signer);
        }
    }

    Err(RegistryError::WrongLabelHint.into())
}

fn own_book(owner: &SpecAddress) -> Address {
    Address::find_program_address(&[LABELS_SEED, &owner.0, &OWN_BOOK_NAME_HASH], &crate::ID).0
}

/// The checks of `begin_inner_intent`, and the recipe that they resolved.
#[inline(never)]
fn checked<'d>(
    witnesses: &Witnesses<'_>,
    args: &BeginInnerIntentArgs<'d>,
    versions: &'d ApprovedVersions<'_>,
    payers: Payers<'d>,
    accounts: &BeginInnerIntent,
    guard: Option<&GuardInputs<'_>>,
) -> Result<Checked<'d>> {
    check_unexpired(args.layout.expires_at)?;

    let options = check_options(args.intent)?;
    require!(args.layout.asserted == options.assertions, RegistryError::WrongSegmentLayout);
    let bumps = StatedBumps { implementation: args.bumps, builder: args.builder_bumps };
    let ApprovedRecipe { mut recipe, pin } = versions.recipe(args.intent, payers, bumps)?;
    let passed = witnesses.own;

    let parts = parts(passed, args)?;
    let chain = PassedAccounts::borrow(parts.chain)?;
    resolve(&mut recipe, &chain)?;

    let check = SpanCheck {
        recipe: &recipe,
        chain: &chain,
        rent_payer: accounts.rent_payer.account(),
        stated_build: &witnesses.stated_build,
        outputs: args.outputs,
        builder_approval: BuilderApproval { pin, program_data: witnesses.program_data },
    };
    let builder_signers = check.check(&parts.span, SpanKind::Inner)?.builder_signers;

    // The guards read the accounts again, and the implementation's table can hold them.
    drop(chain);

    let signers = signer_inputs(&recipe)?;
    if let Some(signed) = args.unchecked_outputs.signed_text() {
        let pda = spec_address(&signed.label_owner);
        require!(!signers.contains(payers.fee), RegistryError::UnexpectedSigner);
        require!(payers.rent == &pda || !signers.contains(payers.rent), RegistryError::UnexpectedSigner);
        let spends_rent = parts.span.iter().any(|instruction| instruction.names(payers.rent));
        require!(!spends_rent || options.assertions, RegistryError::WrongSegmentLayout);
    }

    SpanPayers::of(&recipe, &signers)?.check_slots(&parts.span)?;
    let allowed: Vec<SpecAddress> =
        signers.into_iter().chain([*payers.fee, *payers.rent]).chain(builder_signers).collect();
    let named = span::roles(&parts.span);
    check_signers(&named, &allowed)?;
    let named = raise_writes(named, &parts.built, passed, payers)?;
    check_guarded(&parts, &named, payers.fee, options.assertions)?;

    let scratch = spec_address(accounts.scratch.address());
    require!(named.iter().all(|meta| meta.address != scratch), RegistryError::ScratchInSpan);

    let guards = SegmentGuards {
        recipe: &recipe,
        outputs: args.outputs,
        named: &named,
        guarded: parts.guarded,
        rent_cap: args.layout.rent_cap,
    };
    let preview = matches!(args.unchecked_outputs, UncheckedOutputs::PreviewSignedText { .. });
    let guards = (options.assertions && !preview).then(|| guards.snapshot()).transpose()?;
    let tracked = guard.filter(|_| !preview).map(|guard| guard.tracked(&named, passed, payers.fee)).transpose()?;

    Ok(Checked { recipe, guards, tracked })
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
    let views =
        built.iter().flat_map(|instruction| instruction.accounts).map(|meta| passed.get(usize::from(meta.account)));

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

/// The name of the organization at `publisher`, from its account among `passed`. The registry
/// creates each organization at the address that its name derives, so the name is its own.
/// The publisher of a nested intent's implementation, with the name that its organization account
/// among `passed` holds. The address comes from the document, so the id names the real publisher.
pub(super) fn publisher(
    passed: &[AccountView],
    implementation: sdp_intents_spec::Implementation<'_>,
) -> Result<Publisher> {
    let address = implementation.id().publisher;

    Ok(Publisher { address, name: organization_name(passed, &address)? })
}

fn organization_name(passed: &[AccountView], publisher: &SpecAddress) -> Result<String> {
    let view = passed.iter().find(|view| view.address().as_ref() == publisher.0).ok_or(RegistryError::BadMessage)?;
    let data = owned_data(view, OrganizationV1::DISCRIMINATOR)?;
    let name =
        account_fixed::<OrganizationV1>(&data).and_then(OrganizationV1::name).ok_or(RegistryError::BadMessage)?;

    Ok(printable(name).map_err(not_rendered)?.to_owned())
}

pub(super) fn not_rendered(error: RenderError) -> anchor_lang::Error {
    msg!("begin_inner_intent: {:?}", error);

    RegistryError::BadMessage.into()
}

struct CheckPayers {
    fee: SpecAddress,
    rent: SpecAddress,
}

impl CheckPayers {
    fn from_accounts(accounts: &BeginInnerIntent) -> Self {
        Self { fee: spec_address(accounts.fee_payer.address()), rent: spec_address(accounts.rent_payer.address()) }
    }

    fn borrow(&self) -> Payers<'_> {
        Payers { fee: &self.fee, rent: &self.rent }
    }
}

fn parts<'v>(passed: &'v [AccountView], args: &BeginInnerIntentArgs<'v>) -> Result<Parts<'v>> {
    let layout = &args.layout;
    let chain_len = usize::from(args.chain_len);
    let guarded_end =
        chain_len.checked_add(usize::from(layout.guarded_accounts)).ok_or(ProgramError::ArithmeticOverflow)?;
    let built = IndexedInstructions::parse(args.instructions)
        .map_err(|_| RegistryError::WrongInstruction)?
        .collect::<core::result::Result<Vec<_>, _>>()
        .map_err(|_| RegistryError::WrongInstruction)?;
    require!(built.len() == usize::from(layout.built), RegistryError::WrongSegmentLayout);

    let span = span::from_indexed(&built, passed)?;
    span::refuse_intent_checks(&span)?;

    Ok(Parts {
        chain: passed.get(..chain_len).ok_or(RegistryError::WrongRecipeAccount)?,
        guarded: passed.get(chain_len..guarded_end).ok_or(RegistryError::WrongGuardedAccounts)?,
        built,
        span,
    })
}

/// The guarded accounts are the ones that the built instructions can change, as `begin_intent`
/// guards them, and none when the intent turns the assertions off.
fn check_guarded(parts: &Parts<'_>, named: &[Meta], fee_payer: &SpecAddress, assertions: bool) -> Result<()> {
    let expected = match assertions {
        true => guarded_addresses(named.iter().copied(), fee_payer),
        false => Vec::new(),
    };
    let addresses: Vec<_> = parts.guarded.iter().map(|view| spec_address(view.address())).collect();
    require!(addresses == expected, RegistryError::WrongGuardedAccounts);

    Ok(())
}
