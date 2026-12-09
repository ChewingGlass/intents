//! `check_intent`: `verify_intent` for instructions that a program runs by CPI (`DESIGN.md`, 4.7). A
//! program that signs for a PDA calls `check_intent` with the instructions as data, runs them, then
//! calls `assert_intent`. When the intent keeps its assertions, the check writes the guards to the
//! fee payer's snapshot, as `verify_intent` does. `check_intent_message` also returns the intent's
//! part of the message, for a program that acts for a signed message, and `check_intent_digest`
//! returns its SHA-256.
//!
//! The remaining accounts are the implementation's table and the builder's last round
//! (`chain_len`), then the guarded accounts, then any other account that the instructions name.
//! The instructions name each account by its index in them ([`IndexedInstructions`]). A static or a
//! program recipe is checked. The caller signs for a PDA, so a built signer must be a payer, a
//! signer input, or an account that the builder creates.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::cpi::set_return_data;
use sdp_intents_bunker_text::offchain::SignedForm;
use sdp_intents_engine::payers::{is_funder_slot, system_funding, SystemCall};
use sdp_intents_engine::Condition;
use sdp_intents_engine::{Chain, Payers, Recipe};
use sdp_intents_guards::{guarded_addresses, Meta};
use sdp_intents_inner_intent::FreshAccount;
use sdp_intents_owner_schemes::{Ed25519, OwnerSignature};
use sdp_intents_render::{printable, Name, NameSource, Publisher, RenderError, Values};
use sdp_intents_spec::builder::{AccountMetaV1, IndexedInstruction, IndexedInstructions, InstructionHeaderV1};
use sdp_intents_spec::labels::{repeats_a_label, Labels, LABELS_SEED, OWN_BOOK_NAME_HASH};
use sdp_intents_spec::wire::PodU16;
use sdp_intents_spec::{account_fixed, AccountRole, Address as SpecAddress, RecipeKind};

use crate::error::RegistryError;
use crate::instructions::{AuthorizeIntentArgs, CheckArgs, CheckIntent};
use crate::state::organization::OrganizationV1;
use crate::state::{owned_data, snapshot, spec_address};
use crate::verify::chain::PassedAccounts;
use crate::verify::guards::SegmentGuards;
use crate::verify::nested::{UncheckedOutputs, Witnesses};
use crate::verify::stated::StatedText;
use crate::verify::{
    check_options, check_unexpired, program_recipe, refused, registry, resolve, stated_recipe, static_recipe,
    GuardPlace, SegmentLayout, StatedBumps,
};

/// The accounts and the built instructions of a check.
struct Parts<'v> {
    chain: &'v [AccountView],
    guarded: &'v [AccountView],
    built: Vec<IndexedInstruction<'v>>,
}

pub fn check_intent(accounts: &CheckIntent, passed: &[AccountView], args: CheckArgs<'_>) -> Result<()> {
    let interface = accounts.interface_version.document()?;
    let implementation = accounts.implementation_version.document()?;
    let documents = [&*interface, &*implementation];
    let payers = CheckPayers::from_accounts(accounts);
    let (target, passed) = GuardTarget::split(passed, &args.layout)?;
    let witnesses = Witnesses::split(passed, args.nested)?;
    let payers = payers.borrow();
    let checked =
        checked(witnesses.own, witnesses.stated_build, &args, documents, payers, CheckContext { accounts, target })?;
    witnesses.check_stated(&checked.recipe, StatedText::Skipped)?;
    witnesses.check(&checked.recipe, args.outputs, &[], UncheckedOutputs::Allowed)?;

    checked.returned.map_or(Ok(()), |guards| returned(&guards, &[]))
}

/// The return data contains the checked intent text with its implementation identity, after the
/// returned guards when the check returns them ([`returned`]). Message accounts include the amount
/// mints and the implementation publisher.
pub fn check_intent_message(accounts: &CheckIntent, passed: &[AccountView], args: CheckArgs<'_>) -> Result<()> {
    let part = checked_part(accounts, passed, args, UncheckedOutputs::Allowed)?;

    returned(&part.guards.unwrap_or_default(), part.text.as_bytes())
}

/// [`check_intent_message`] with the SHA-256 of the part in place of the part.
pub fn check_intent_digest(accounts: &CheckIntent, passed: &[AccountView], args: CheckArgs<'_>) -> Result<()> {
    let part = checked_part(accounts, passed, args, UncheckedOutputs::Allowed)?;

    returned(&part.guards.unwrap_or_default(), &anchor_lang::sha256(part.text.as_bytes()))
}

/// The owner signs the part, then the suffix, as they are or inside the off-chain message that
/// `envelope` heads. `unchecked` is `Refused` for a wallet that limits which intents it runs,
/// because nothing at run time holds an unchecked output to the intent that its witness names.
pub fn authorize_intent(
    accounts: &CheckIntent,
    passed: &[AccountView],
    args: AuthorizeIntentArgs<'_>,
    unchecked: UncheckedOutputs,
) -> Result<()> {
    let form = SignedForm::parse(args.envelope).map_err(|_| RegistryError::BadEnvelope)?;
    let part = checked_part(accounts, passed, args.check, unchecked)?;
    let signature = OwnerSignature::new(args.signature.kind, args.signature.bytes);
    verify_signed(&form, &args.owner, signature, part.text.as_bytes(), args.suffix)?;

    part.guards.map_or(Ok(()), |guards| returned(&guards, &[]))
}

/// The owner signed `part`, then `suffix`, as they are or inside the off-chain message that `form` heads.
/// Only an Ed25519 owner passes. `proofs.rs` checks it. It is inlined, so the handler pays no extra call.
#[inline(always)]
pub(super) fn verify_signed(
    form: &SignedForm<'_>,
    owner: &Address,
    signature: OwnerSignature<'_>,
    part: &[u8],
    suffix: &[u8],
) -> core::result::Result<(), RegistryError> {
    let owner = owner.to_bytes();
    let preamble = form.preamble(&owner, &[part, suffix]).map_err(|_| RegistryError::BadEnvelope)?;
    let [domain, wire, length] = preamble.pieces();

    signature
        .verify::<Ed25519>(&owner, &[domain, wire, length, part, suffix])
        .map_err(|_| RegistryError::WrongAuthorization)
}

/// The most return data that a program can set.
const MAX_RETURN_DATA: usize = 1_024;

/// Sets the return data to the returned guards, then `payload`. The guards are a `u16` length and
/// the bytes, and none returned is a length of zero. A check with no guards to return and no
/// payload sets nothing.
fn returned(guards: &[u8], payload: &[u8]) -> Result<()> {
    if guards.is_empty() {
        set_return_data(payload);

        return Ok(());
    }

    let len = u16::try_from(guards.len()).map_err(|_| RegistryError::SnapshotTooLarge)?;
    let data = [&len.to_le_bytes()[..], guards, payload].concat();
    require!(data.len() <= MAX_RETURN_DATA, RegistryError::SnapshotTooLarge);
    set_return_data(&data);

    Ok(())
}

/// The intent's part of the message, and the guards that the check returns.
struct CheckedPart {
    text: String,
    guards: Option<Vec<u8>>,
}

fn checked_part(
    accounts: &CheckIntent,
    passed: &[AccountView],
    check: CheckArgs<'_>,
    unchecked: UncheckedOutputs,
) -> Result<CheckedPart> {
    let interface = accounts.interface_version.document()?;
    let implementation = accounts.implementation_version.document()?;
    let documents = [&*interface, &*implementation];
    let payers = CheckPayers::from_accounts(accounts);
    let (target, passed) = GuardTarget::split(passed, &check.layout)?;
    let witnesses = Witnesses::split(passed, check.nested)?;
    let own = witnesses.own;
    let payers = payers.borrow();
    let Checked { recipe, returned } =
        checked(own, witnesses.stated_build, &check, documents, payers, CheckContext { accounts, target })?;

    let chain = PassedAccounts::borrow(own)?;

    // The signer's labels come first, so that they win over a derived name. They apply to every
    // message of the intent, nested ones included, as the planner renders them.
    let labeled: Vec<Name> = book_names(&chain, check.labels.unwrap_or_default(), &recipe)?
        .into_iter()
        .chain(names(&recipe, &chain)?)
        .collect();
    let intents = witnesses.check(&recipe, check.outputs, &labeled, unchecked)?;
    let stated_intent = witnesses.check_stated(&recipe, StatedText::Rendered { names: &labeled })?;
    let organization = organization_name(own, &recipe.implementation().id().publisher)?;
    let values = Values {
        recipe: &recipe,
        chain: &chain,
        outputs: check.outputs,
        intents: &intents,
        stated_intent: stated_intent.as_deref(),
        names: &labeled,
        unbound: 0,
    };
    let part = values.message(&organization).map_err(not_rendered)?;

    Ok(CheckedPart { text: part.text(), guards: returned })
}

/// Where a check writes its guards: the snapshot account, which comes first among the remaining
/// accounts with the System program, or the return data.
enum GuardTarget<'v> {
    Off,
    Account(&'v AccountView),
    Returned,
}

impl<'v> GuardTarget<'v> {
    /// The target that the layout names, and the remaining accounts after the snapshot's.
    fn split(passed: &'v [AccountView], layout: &SegmentLayout) -> Result<(Self, &'v [AccountView])> {
        match layout.guards {
            GuardPlace::Off => Ok((Self::Off, passed)),
            GuardPlace::Returned => Ok((Self::Returned, passed)),
            GuardPlace::Account => {
                let [snapshot, system, rest @ ..] = passed else { return Err(RegistryError::WrongAccount.into()) };
                require!(*system.address() == SYSTEM_PROGRAM, RegistryError::WrongAccount);

                Ok((Self::Account(snapshot), rest))
            }
        }
    }
}

const SYSTEM_PROGRAM: Address = Address::new_from_array([0; 32]);

/// The recipe that a check resolved, and the guards that it returns to the calling program.
struct Checked<'d> {
    recipe: Recipe<'d>,
    returned: Option<Vec<u8>>,
}

/// The implementation's names. Each address derives here, so each label comes from the approved
/// document.
fn names(recipe: &Recipe<'_>, chain: &PassedAccounts<'_>) -> Result<Vec<Name>> {
    let values = Values::new(recipe, chain);

    values.own_names().map_err(not_rendered)
}

/// The label hints carry the signer's book address and the index of each entry.
fn book_names(chain: &PassedAccounts<'_>, labels: &[u8], recipe: &Recipe<'_>) -> Result<Vec<Name>> {
    let Some((book, hints)) = labels.split_first_chunk::<32>() else {
        require!(labels.is_empty(), RegistryError::WrongLabelHint);
        return Ok(Vec::new());
    };

    let (hints, rest) = hints.as_chunks::<2>();
    require!(rest.is_empty(), RegistryError::WrongLabelHint);

    let owner = book_owner(book, recipe)?;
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
        let seeds: [&[u8]; 3] = [LABELS_SEED, &signer.0, &OWN_BOOK_NAME_HASH];

        if Address::find_program_address(&seeds, &crate::ID).0.to_bytes() == *book {
            return Ok(signer);
        }
    }

    Err(RegistryError::WrongLabelHint.into())
}

/// The checks of `check_intent`, and the recipe that they resolved.
fn checked<'d>(
    passed: &[AccountView],
    stated_build: &[u8],
    args: &CheckArgs<'d>,
    documents: [&'d [u8]; 2],
    payers: Payers<'d>,
    context: CheckContext<'_>,
) -> Result<Checked<'d>> {
    let accounts = context.accounts;
    check_unexpired(args.layout.expires_at)?;

    let options = check_options(args.intent)?;
    let bumps = StatedBumps { implementation: args.bumps, builder: args.builder_bumps };
    let mut recipe = stated_recipe(documents, args.intent, payers, bumps)?;
    registry::check_indexes(
        &accounts.interface_index,
        &accounts.implementation_index,
        registry::DocumentIds::of(&recipe),
    )?;

    let parts = parts(passed, args)?;
    let chain = PassedAccounts::borrow(parts.chain)?;
    resolve(&mut recipe, &chain)?;

    let build = SpanBuild { passed, stated_build, rent_payer: accounts.rent_payer.account() };
    let builder_signers = build.verify(&recipe, &chain, &parts.built, args.outputs)?;

    // The System program writes the fee payer when the check writes the guards, and the
    // implementation's table can hold it.
    drop(chain);

    let signers = signer_inputs(&recipe)?;
    check_payer_slots(&recipe, &parts.built, passed, payers, &signers)?;
    let allowed: Vec<SpecAddress> =
        signers.into_iter().chain([*payers.fee, *payers.rent]).chain(builder_signers).collect();
    let named = named(&parts.built, passed)?;
    check_signers(&named, &allowed)?;
    let named = raise_writes(named, &parts.built, passed, payers)?;
    check_guarded(&parts, &named, payers.fee, options.assertions)?;

    let guards = SegmentGuards {
        recipe: &recipe,
        outputs: args.outputs,
        named: &named,
        guarded: parts.guarded,
        rent_cap: args.layout.rent_cap,
    };
    let returned = match (context.target, options.assertions) {
        (GuardTarget::Off, false) => None,
        (GuardTarget::Returned, true) => Some(guards.snapshot()?),
        (GuardTarget::Account(snapshot), true) => {
            write_guards(&guards, accounts.fee_payer.account(), snapshot)?;
            None
        }
        (GuardTarget::Off, true) | (GuardTarget::Returned | GuardTarget::Account(_), false) => {
            return Err(RegistryError::WrongSegmentLayout.into())
        }
    };

    Ok(Checked { recipe, returned })
}

struct SpanBuild<'v> {
    passed: &'v [AccountView],
    stated_build: &'v [u8],
    rent_payer: &'v AccountView,
}

impl SpanBuild<'_> {
    fn verify(
        &self,
        recipe: &Recipe<'_>,
        chain: &PassedAccounts<'_>,
        built: &[IndexedInstruction<'_>],
        outputs: &[u8],
    ) -> Result<Vec<SpecAddress>> {
        let passed = self.passed;

        require!(!recipe.interface().is_read(), RegistryError::WrongRecipeKind);

        match recipe.implementation().recipe().map_err(|error| refused(error.into()))? {
            RecipeKind::Static => {
                compare_static(recipe, chain, built, passed)?;
                require!(static_recipe::outputs(recipe)? == outputs, RegistryError::WrongOutputs);

                Ok(Vec::new())
            }
            RecipeKind::Program => {
                let hashed = program_recipe::call(recipe, chain, self.rent_payer, self.stated_build)?;
                require!(hashed.outputs == outputs, RegistryError::WrongOutputs);
                require!(built.len() == hashed.num_instructions, RegistryError::WrongSegmentLayout);

                let section = section(built, passed)?;
                hashed.check_section(&section)?;
                require!(
                    hashed.signers.iter().all(|signer| signs(built, passed, signer)),
                    RegistryError::UnsignedBuilderSigner
                );

                Ok(hashed.signers)
            }
            RecipeKind::Remote
            | RecipeKind::RemoteTransaction
            | RecipeKind::Shielded
            | RecipeKind::Flow
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => Err(RegistryError::WrongRecipeKind.into()),
        }
    }
}

/// The accounts of a check, and where it writes its guards.
struct CheckContext<'v> {
    accounts: &'v CheckIntent,
    target: GuardTarget<'v>,
}

/// Writes the guards to the fee payer's snapshot, as `verify_intent` does. No built instruction may
/// name the snapshot, so only `assert_intent` reads it. A snapshot that signs is a new account,
/// such as a Squads transaction's binding signer, and any other is the fee payer's PDA.
fn write_guards(guards: &SegmentGuards<'_, '_>, fee_payer: &AccountView, snapshot: &AccountView) -> Result<()> {
    let snapshot_address = spec_address(snapshot.address());
    require!(guards.named.iter().all(|meta| meta.address != snapshot_address), RegistryError::SnapshotInSpan);
    require!(fee_payer.is_writable(), RegistryError::FeePayerNotSigner);

    let target = match snapshot.is_signer() {
        true => snapshot::NewSnapshot::Fresh(FreshAccount::of(snapshot).ok_or(RegistryError::SnapshotNotNew)?),
        false => {
            let (address, bump) = snapshot::snapshot_address(fee_payer.address());
            require!(*snapshot.address() == address, RegistryError::WrongAccount);

            snapshot::NewSnapshot::Pda { account: snapshot, bump }
        }
    };

    target.write(fee_payer, &guards.snapshot()?)
}

/// Each instruction that the engine builds for a static recipe must equal the passed one: the
/// program, each account with its role, and the data, byte for byte.
pub(super) fn compare_static(
    recipe: &Recipe<'_>,
    chain: &PassedAccounts<'_>,
    built: &[IndexedInstruction<'_>],
    passed: &[AccountView],
) -> Result<()> {
    require!(static_recipe::count(recipe)? == built.len(), RegistryError::WrongSegmentLayout);

    recipe.instructions(chain).map_err(refused)?.zip(built).try_for_each(|(expected, actual)| {
        let expected = expected.map_err(refused)?;
        require!(address(passed, actual.program)? == *expected.program, RegistryError::WrongInstruction);
        require!(actual.accounts.len() == expected.accounts_len(), RegistryError::WrongInstruction);

        expected.accounts().zip(actual.accounts).try_for_each(|(account, meta)| {
            let account = account.map_err(refused)?;
            require!(address(passed, meta.account)? == *account.address, RegistryError::WrongInstruction);
            require!(meta.role == u8::from(account.role), RegistryError::WrongInstruction);

            Ok::<(), anchor_lang::Error>(())
        })?;

        let data = expected.data().try_fold(Vec::new(), |mut data, segment| {
            data.extend_from_slice(segment.map_err(refused)?.as_slice());

            Ok::<Vec<u8>, anchor_lang::Error>(data)
        })?;
        require!(data.as_slice() == actual.data, RegistryError::WrongInstruction);

        Ok(())
    })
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

/// A payer that is no signer input sits only in a funder slot, and a System funder slot spends at
/// most the rent of what it funds, as `verify_intent` requires (F33). So no built instruction can
/// take that payer's lamports for anything but rent.
fn check_payer_slots(
    recipe: &Recipe<'_>,
    built: &[IndexedInstruction<'_>],
    passed: &[AccountView],
    payers: Payers<'_>,
    signer_inputs: &[SpecAddress],
) -> Result<()> {
    let guarded: Vec<SpecAddress> =
        [*payers.fee, *payers.rent].into_iter().filter(|payer| !signer_inputs.contains(payer)).collect();

    if guarded.is_empty() {
        return Ok(());
    }

    let slots = recipe.funder_slots().collect::<core::result::Result<Vec<_>, _>>().map_err(refused)?;

    for (position, instruction) in built.iter().enumerate() {
        let program = address(passed, instruction.program)?;

        for (index, meta) in instruction.accounts.iter().enumerate() {
            if !guarded.contains(&address(passed, meta.account)?) {
                continue;
            }

            let slot = is_funder_slot(&slots, &program, instruction.data, index);
            require!(slot && funds_rent_only(built, passed, position)?, RegistryError::PayerOutsideFunderSlot);
        }
    }

    Ok(())
}

/// Whether the built instruction at `position` spends at most the rent of what it funds. Another
/// program than System sets the lamports of what it creates itself.
fn funds_rent_only(built: &[IndexedInstruction<'_>], passed: &[AccountView], position: usize) -> Result<bool> {
    let call_of = |position: usize| -> Result<Option<(Vec<SpecAddress>, &[u8])>> {
        let Some(instruction) = built.get(position) else { return Ok(None) };

        if address(passed, instruction.program)? != SpecAddress(SYSTEM_PROGRAM.to_bytes()) {
            return Ok(None);
        }

        let accounts = instruction.accounts.iter().map(|meta| address(passed, meta.account)).collect::<Result<_>>()?;

        Ok(Some((accounts, instruction.data)))
    };
    let Some((accounts, data)) = call_of(position)? else { return Ok(true) };
    let next = position.checked_add(1).map(call_of).transpose()?.flatten();
    let call = SystemCall { data, accounts: &accounts };
    let next_call = next.as_ref().map(|(accounts, data)| SystemCall { data, accounts });

    let Some(funding) = system_funding(call, next_call) else { return Ok(false) };
    let space = usize::try_from(funding.space).map_err(|_| RegistryError::PayerOutsideFunderSlot)?;
    let rent = Rent::get()?.try_minimum_balance(space).map_err(|_| RegistryError::PayerOutsideFunderSlot)?;

    Ok(funding.lamports <= rent)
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

/// The address of each required signer input.
fn signer_inputs(recipe: &Recipe<'_>) -> Result<Vec<SpecAddress>> {
    recipe
        .signer_authorities()
        .map_err(refused)?
        .map(|condition| match condition.map_err(refused)? {
            Condition::NoAuthorityChange { owner } => Ok(owner),
            Condition::Outflow { .. }
            | Condition::Inflow { .. }
            | Condition::NoOtherOutflows { .. }
            | Condition::InvokesOnly
            | Condition::Delegates { .. }
            | Condition::NoDelegate { .. }
            | Condition::Closes { .. }
            | Condition::SetsAuthority { .. } => Err(RegistryError::RecipeRefused.into()),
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
    msg!("check_intent_message: {}", error);

    RegistryError::BadMessage.into()
}

struct CheckPayers {
    fee: SpecAddress,
    rent: SpecAddress,
}

impl CheckPayers {
    fn from_accounts(accounts: &CheckIntent) -> Self {
        Self { fee: spec_address(accounts.fee_payer.address()), rent: spec_address(accounts.rent_payer.address()) }
    }

    fn borrow(&self) -> Payers<'_> {
        Payers { fee: &self.fee, rent: &self.rent }
    }
}

fn parts<'v>(passed: &'v [AccountView], args: &CheckArgs<'v>) -> Result<Parts<'v>> {
    let layout = &args.layout;
    let chain_len = usize::from(args.chain_len);
    let guarded_end =
        chain_len.checked_add(usize::from(layout.guarded_accounts)).ok_or(ProgramError::ArithmeticOverflow)?;
    let built = IndexedInstructions::parse(args.instructions)
        .map_err(|_| RegistryError::WrongInstruction)?
        .collect::<core::result::Result<Vec<_>, _>>()
        .map_err(|_| RegistryError::WrongInstruction)?;
    require!(built.len() == usize::from(layout.built), RegistryError::WrongSegmentLayout);

    Ok(Parts {
        chain: passed.get(..chain_len).ok_or(RegistryError::WrongRecipeAccount)?,
        guarded: passed.get(chain_len..guarded_end).ok_or(RegistryError::WrongGuardedAccounts)?,
        built,
    })
}

/// The guarded accounts are the ones that the built instructions can change, as `verify_intent`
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

fn address(passed: &[AccountView], index: u8) -> Result<SpecAddress> {
    passed
        .get(usize::from(index))
        .map(|view| spec_address(view.address()))
        .ok_or(RegistryError::WrongInstruction.into())
}

/// The instructions in the layout of the builder's instruction section.
pub(super) fn section(built: &[IndexedInstruction<'_>], passed: &[AccountView]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();

    for instruction in built {
        let header = InstructionHeaderV1 {
            program: address(passed, instruction.program)?,
            num_accounts: u8::try_from(instruction.accounts.len()).map_err(|_| RegistryError::WrongInstruction)?,
            data_len: PodU16::new(u16::try_from(instruction.data.len()).map_err(|_| RegistryError::WrongInstruction)?),
        };
        bytes.extend_from_slice(bytemuck::bytes_of(&header));

        for meta in instruction.accounts {
            let account = address(passed, meta.account)?;
            bytes.extend_from_slice(bytemuck::bytes_of(&AccountMetaV1 { address: account, role: meta.role }));
        }

        bytes.extend_from_slice(instruction.data);
    }

    Ok(bytes)
}

fn signs(built: &[IndexedInstruction<'_>], passed: &[AccountView], signer: &SpecAddress) -> bool {
    built.iter().flat_map(|instruction| instruction.accounts).any(|meta| {
        meta.role().is_ok_and(|role| role.signer())
            && address(passed, meta.account).is_ok_and(|account| account == *signer)
    })
}

fn named(built: &[IndexedInstruction<'_>], passed: &[AccountView]) -> Result<Vec<Meta>> {
    built
        .iter()
        .flat_map(|instruction| instruction.accounts)
        .map(|meta| {
            let role = meta.role().map_err(|_| RegistryError::WrongInstruction)?;

            Ok(Meta { address: address(passed, meta.account)?, role })
        })
        .collect()
}
