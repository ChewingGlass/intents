use intents_engine::{Chain, Payers, Recipe, Resolution};
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Intent, RecipeKind};

use crate::labels::book_names;
use crate::plan::organization;
use crate::shielded::{self};
use crate::stated::{stated_message, StatedMessage};
use crate::PlanError;
use intents_engine::{intent_output, CheckedBy};
use intents_render::{intent_outputs, Column, MessagePart, Name, NameSource, NestedChecks, Publisher, Values};
use intents_spec::invocation::execute_args::{NestedView, OutputIntentView};

use super::decode::{account, decode, document, indexed_instructions};
use super::{
    DecodedVerify, Part, RecipeAccounts, Rendered, ShieldedPart, VerifyError, IMPLEMENTATION_VERSION,
    INTERFACE_VERSION, RECIPE_ACCOUNTS, RENT_PAYER,
};
/// The signer's book, and the accounts that sign the transaction, one of which must own it.
#[derive(Clone, Copy)]
pub(super) struct Labeled<'l> {
    pub(super) book: Option<&'l Address>,
    pub(super) signers: &'l [Address],
    /// The entries of the book that a registry check names. A registry check prints only these.
    pub(super) hints: Option<&'l [u16]>,
    pub(super) column: Column,
}

impl Labeled<'_> {
    /// The book's names first, so that a signer's label wins over a derived name.
    pub(super) fn names<C: Chain>(&self, chain: &C, recipe: &Recipe<'_>) -> Result<Vec<Name>, VerifyError> {
        let book = book_names(chain, self.book, self.signers)?;
        let entries = match self.hints {
            None => book,
            Some(hints) => hints.iter().filter_map(|hint| book.get(usize::from(*hint)).cloned()).collect(),
        };

        let owner = self
            .book
            .filter(|_| self.column == Column::LegacyMessage)
            .and_then(|book| crate::labels::book_owner(book, self.signers))
            .map(|owner| Name {
                address: owner,
                label: "your vault".to_owned(),
                source: NameSource::SignersBook { owner },
            });

        Ok(owner.into_iter().chain(entries).chain(own_names(recipe, chain)?).collect())
    }
}

/// The intent's part of the message, rendered from the documents in the version accounts and the
/// whole intent.
/// Takes the implementation's accounts from the instruction of a landed call. A derived recipe
/// resolves them from the chain.
pub(super) fn state_recipe_accounts(recipe: &mut Recipe<'_>, verify: &DecodedVerify<'_>) -> Result<(), VerifyError> {
    match verify.recipe_accounts {
        RecipeAccounts::Derived => Ok(()),
        RecipeAccounts::Landed => {
            let landed: Vec<Address> = verify.accounts.iter().skip(RECIPE_ACCOUNTS).map(|meta| meta.address).collect();

            recipe.state_landed_accounts(&landed, verify.bumps).map_err(|error| PlanError::from(error).into())
        }
    }
}

pub(super) fn part<C: Chain>(
    verify: &DecodedVerify<'_>,
    whole: Option<&[u8]>,
    payers: Payers<'_>,
    chain: &C,
    labeled: Labeled<'_>,
) -> Result<Part, VerifyError> {
    let book = labeled.book;
    let intent = Intent::parse(verify.intent).map_err(|_| VerifyError::BadBeginIntent(verify.position))?;
    let interface_version = account(verify, INTERFACE_VERSION)?;
    let implementation_version = account(verify, IMPLEMENTATION_VERSION)?;

    let (Some(interface), Some(implementation)) =
        (chain.account(&interface_version), chain.account(&implementation_version))
    else {
        return Ok(Part::Missing(vec![interface_version, implementation_version]));
    };

    let interface = document(&interface_version, &interface, DocumentKind::Interface, intent.interface())?;
    let implementation =
        document(&implementation_version, &implementation, DocumentKind::Implementation, intent.implementation())?;
    let whole = whole.ok_or(VerifyError::BadBeginIntent(verify.position))?;
    let mut recipe = Recipe::parse(interface, implementation, whole, payers).map_err(PlanError::from)?;
    state_recipe_accounts(&mut recipe, verify)?;

    if let Resolution::Missing(missing) = recipe.resolve(chain).map_err(PlanError::from)? {
        return Ok(Part::Missing(missing.addresses().copied().collect()));
    }

    if recipe.bumps().map_err(PlanError::from)?.as_slice() != verify.bumps {
        return Err(VerifyError::NonCanonicalBump(verify.position));
    }

    if let Some(book) = book.filter(|book| chain.account(book).is_none()) {
        return Ok(Part::Missing(vec![*book]));
    }

    let names = labeled.names(chain, &recipe)?;
    let nested = &verify.nested;
    let expected = intent_outputs(&recipe, verify.outputs).map_err(PlanError::from)?;
    let rendering = Rendering { names: &names, column: labeled.column, outputs: &expected };
    let intents = match output_intent_messages(verify, nested, chain, rendering)? {
        OutputIntentTexts::Missing(addresses) => return Ok(Part::Missing(addresses)),
        OutputIntentTexts::Rendered(messages) => messages,
    };

    let stated_intent = match stated_message(&recipe, nested.stated_build, chain, &names, labeled.column)? {
        StatedMessage::Missing(addresses) => return Ok(Part::Missing(addresses)),
        StatedMessage::Rendered(message) => StatedMessage::text(message),
    };

    let values = Values {
        recipe: &recipe,
        chain,
        outputs: verify.outputs,
        intents: &intents,
        stated_intent: stated_intent.as_deref(),
        names: &names,
    };

    let missing: Vec<Address> = values
        .message_accounts()
        .map_err(PlanError::from)?
        .into_iter()
        .filter(|address| chain.account(address).is_none())
        .collect();

    if !missing.is_empty() {
        return Ok(Part::Missing(missing));
    }

    let publisher = recipe.implementation().id().publisher;
    let message =
        values.transaction_part(&organization(chain, &publisher)?, labeled.column).map_err(PlanError::from)?;
    recipe_part(&recipe, chain, message, verify.rent_cap)
}

/// The names of the recipe's implementation, which the message and each nested message print.
fn own_names<C: Chain>(recipe: &Recipe<'_>, chain: &C) -> Result<Vec<Name>, VerifyError> {
    let values = Values::new(recipe, chain);

    Ok(values.own_names().map_err(PlanError::from)?)
}

/// The accounts that the output intents' messages still need, or the messages in order.
pub(super) enum OutputIntentTexts {
    Missing(Vec<Address>),
    Rendered(Vec<String>),
}

/// The outer message's names, and the column that an output intent renders in: its implementation's
/// message, or its interface's display for a history title. `outputs` are the outer intent's
/// intent outputs, which show what checks each output intent when it runs.
#[derive(Clone, Copy)]
pub(super) struct Rendering<'n> {
    pub(super) names: &'n [Name],
    pub(super) column: Column,
    pub(super) outputs: &'n [[u8; 32]],
}

/// An output intent's rendering, with what checks its instructions when they run.
#[derive(Clone, Copy)]
struct OutputIntentRendering<'n> {
    rendering: Rendering<'n>,
    checks: NestedChecks,
}

/// Each output intent's message, or its display, with the outer message's names. `execute` checks
/// each output intent against its intent output, so the verifier only renders it, from the output intent's
/// documents and accounts.
pub(super) fn output_intent_messages<C: Chain>(
    verify: &DecodedVerify<'_>,
    nested: &NestedView<'_>,
    chain: &C,
    rendering: Rendering<'_>,
) -> Result<OutputIntentTexts, VerifyError> {
    let bad = || VerifyError::BadBeginIntent(verify.position);
    let mut output_intents = output_intent_accounts(&verify.accounts, nested).ok_or_else(bad)?;
    let mut missing = Vec::new();
    let mut messages = Vec::new();

    for (at, output_intent) in nested.output_intents.iter().enumerate() {
        let (own, tail) = output_intents.split_at_checked(output_intent.accounts_len.count()).ok_or_else(bad)?;
        output_intents = tail;
        let checks = match (rendering.column, rendering.outputs.get(at)) {
            (Column::Display, _) => NestedChecks::Own,
            (Column::Message | Column::BareMessage | Column::LegacyMessage, Some(output)) => {
                output_intent_checks(output_intent, own, output, verify.position)?
            }
            (Column::Message | Column::BareMessage | Column::LegacyMessage, None) => return Err(bad()),
        };
        let shown = OutputIntentRendering { rendering, checks };

        match output_intent_message(output_intent, own, chain, verify.position, shown)? {
            OutputIntentTexts::Missing(addresses) => missing.extend(addresses),
            OutputIntentTexts::Rendered(rendered) => messages.extend(rendered),
        }
    }

    Ok(if missing.is_empty() { OutputIntentTexts::Rendered(messages) } else { OutputIntentTexts::Missing(missing) })
}

fn output_intent_accounts<'a>(
    accounts: &'a [crate::AccountMeta],
    nested: &NestedView<'_>,
) -> Option<&'a [crate::AccountMeta]> {
    let total: usize = nested.output_intents.iter().map(|output_intent| output_intent.accounts_len.count()).sum();
    let end = accounts.len().checked_sub(nested.stated_indexes())?.checked_sub(nested.builder_program_data.count())?;

    accounts.get(end.checked_sub(total)?..end)
}

pub struct PassedOutputIntent<'a> {
    pub intent: &'a [u8],
    pub rent_payer: Address,
}

/// One step of an `execute`: its intent, its rent payer, and the intent and payer of each of its
/// output intents.
pub struct PassedStep<'a> {
    pub intent: &'a [u8],
    pub rent_payer: Address,
    pub output_intents: Vec<PassedOutputIntent<'a>>,
}

/// Reads each step of `execute`.
pub fn passed_steps(instruction: &crate::Instruction) -> Result<Vec<PassedStep<'_>>, VerifyError> {
    decode(0, instruction)?.iter().map(passed_step).collect()
}

/// The instructions that each step of `execute` supplies, over the step's recipe accounts, in the
/// order of the steps. A step that supplies none has an empty list.
pub fn supplied_instructions(instruction: &crate::Instruction) -> Result<Vec<Vec<crate::Instruction>>, VerifyError> {
    decode(0, instruction)?.iter().map(step_supplied).collect()
}

fn step_supplied(verify: &DecodedVerify<'_>) -> Result<Vec<crate::Instruction>, VerifyError> {
    if verify.supplied.is_empty() {
        return Ok(Vec::new());
    }

    let bad = || VerifyError::BadSegment(verify.position);
    let recipe_accounts = verify.accounts.get(RECIPE_ACCOUNTS..).ok_or_else(bad)?;

    indexed_instructions(verify.supplied, recipe_accounts, bad)
}

fn passed_step<'a>(verify: &DecodedVerify<'a>) -> Result<PassedStep<'a>, VerifyError> {
    let bad = || VerifyError::BadBeginIntent(verify.position);
    let mut accounts = output_intent_accounts(&verify.accounts, &verify.nested).ok_or_else(bad)?;
    let output_intents = verify
        .nested
        .output_intents
        .iter()
        .map(|output_intent| {
            let (own, tail) = accounts.split_at_checked(output_intent.accounts_len.count()).ok_or_else(bad)?;
            accounts = tail;
            let rent_payer = own
                .get(OUTPUT_INTENT_FIXED_ACCOUNTS.saturating_add(output_intent.rent_payer.position()))
                .ok_or_else(bad)?
                .address;

            Ok(PassedOutputIntent { intent: output_intent.intent, rent_payer })
        })
        .collect::<Result<_, VerifyError>>()?;

    Ok(PassedStep { intent: verify.intent, rent_payer: account(verify, RENT_PAYER)?, output_intents })
}

/// The two indexes and the two versions come before an output intent's other accounts.
const OUTPUT_INTENT_INTERFACE_VERSION: usize = 2;
const OUTPUT_INTENT_IMPLEMENTATION_VERSION: usize = 3;
const OUTPUT_INTENT_FIXED_ACCOUNTS: usize = 4;

/// What checks an output intent's instructions when they run: the output intent itself when its intent output
/// binds it, or else nothing. `execute` refuses an output that binds neither.
fn output_intent_checks(
    output_intent: &OutputIntentView<'_>,
    accounts: &[crate::AccountMeta],
    output: &[u8; 32],
    position: usize,
) -> Result<NestedChecks, VerifyError> {
    let bad = || VerifyError::BadBeginIntent(position);
    let indexed = accounts.get(OUTPUT_INTENT_FIXED_ACCOUNTS..).ok_or_else(bad)?;
    let instructions = indexed_instructions(output_intent.instructions, indexed, bad)?;
    let form_hash = crate::output_intent::message_form_hash(&instructions)?;

    let checked_by = CheckedBy::Intent(output_intent.intent);

    match intent_output(&form_hash, &checked_by).map_err(PlanError::from)? == *output {
        true => Ok(NestedChecks::Own),
        false => Ok(NestedChecks::Nothing),
    }
}

fn output_intent_message<C: Chain>(
    output_intent: &OutputIntentView<'_>,
    accounts: &[crate::AccountMeta],
    chain: &C,
    position: usize,
    rendering: OutputIntentRendering<'_>,
) -> Result<OutputIntentTexts, VerifyError> {
    let address =
        |index: usize| accounts.get(index).map(|meta| meta.address).ok_or(VerifyError::BadBeginIntent(position));
    let rent_payer = address(OUTPUT_INTENT_FIXED_ACCOUNTS.saturating_add(output_intent.rent_payer.position()))?;
    let payers = Payers { fee: &rent_payer, rent: &rent_payer };
    let own = OutputIntentBytes { intent: output_intent.intent, outputs: output_intent.outputs };

    Ok(match output_intent_part(&own, accounts, payers, chain, position, rendering)? {
        PartText::Missing(addresses) => OutputIntentTexts::Missing(addresses),
        PartText::Rendered(part) => OutputIntentTexts::Rendered(vec![part.nested_text()]),
        PartText::Displayed(text) => OutputIntentTexts::Rendered(vec![text]),
    })
}

/// The message part or the display of an output intent, or the accounts that it still needs.
enum PartText {
    Missing(Vec<Address>),
    Rendered(MessagePart),
    Displayed(String),
}

/// An output intent: its intent and its outputs.
#[derive(Clone, Copy)]
struct OutputIntentBytes<'d> {
    intent: &'d [u8],
    outputs: &'d [u8],
}

/// The intent's nested text, or its display, with the outer message's names.
fn output_intent_part<C: Chain>(
    output_intent: &OutputIntentBytes<'_>,
    accounts: &[crate::AccountMeta],
    payers: Payers<'_>,
    chain: &C,
    position: usize,
    shown: OutputIntentRendering<'_>,
) -> Result<PartText, VerifyError> {
    let rendering = shown.rendering;
    let address =
        |index: usize| accounts.get(index).map(|meta| meta.address).ok_or(VerifyError::BadBeginIntent(position));
    let intent = Intent::parse(output_intent.intent).map_err(|_| VerifyError::BadBeginIntent(position))?;
    let interface_version = address(OUTPUT_INTENT_INTERFACE_VERSION)?;
    let implementation_version = address(OUTPUT_INTENT_IMPLEMENTATION_VERSION)?;

    let (Some(interface), Some(implementation)) =
        (chain.account(&interface_version), chain.account(&implementation_version))
    else {
        return Ok(PartText::Missing(vec![interface_version, implementation_version]));
    };

    let interface = document(&interface_version, &interface, DocumentKind::Interface, intent.interface())?;
    let implementation =
        document(&implementation_version, &implementation, DocumentKind::Implementation, intent.implementation())?;
    let mut recipe = Recipe::parse(interface, implementation, output_intent.intent, payers).map_err(PlanError::from)?;

    if let Resolution::Missing(missing) = recipe.resolve(chain).map_err(PlanError::from)? {
        return Ok(PartText::Missing(missing.addresses().copied().collect()));
    }

    let values = Values { outputs: output_intent.outputs, names: rendering.names, ..Values::new(&recipe, chain) };
    let missing: Vec<Address> = values
        .message_accounts()
        .map_err(PlanError::from)?
        .into_iter()
        .filter(|address| chain.account(address).is_none())
        .collect();

    if !missing.is_empty() {
        return Ok(PartText::Missing(missing));
    }

    match rendering.column {
        Column::Message | Column::BareMessage | Column::LegacyMessage => {
            let publisher = recipe.implementation().id().publisher;
            let publishers = [Publisher { address: publisher, name: organization(chain, &publisher)? }];
            let part = values.nested_part(&publishers, rendering.column, shown.checks).map_err(PlanError::from)?;

            Ok(PartText::Rendered(part))
        }
        Column::Display => {
            let display = recipe.interface().display().map_err(PlanError::from)?;

            Ok(PartText::Displayed(values.render(display, Column::Display).map_err(PlanError::from)?))
        }
    }
}

fn recipe_part<C: Chain>(
    recipe: &Recipe<'_>,
    chain: &C,
    message: MessagePart,
    rent_cap: u64,
) -> Result<Part, VerifyError> {
    let shielded = match recipe.implementation().recipe().map_err(PlanError::from)? {
        RecipeKind::Shielded => {
            let circuit = shielded::circuit_address(recipe)?;

            if chain.account(&circuit).is_none() {
                return Ok(Part::Missing(vec![circuit]));
            }

            Some(ShieldedPart { spend: shielded::spend(recipe, chain)?, pool: shielded::pool(recipe)? })
        }
        RecipeKind::Static
        | RecipeKind::Program
        | RecipeKind::Remote
        | RecipeKind::RemoteTransaction
        | RecipeKind::Read
        | RecipeKind::RemoteOutputs => None,
    };

    Ok(Part::Rendered(Box::new(Rendered {
        part: message.with_rent_cap(rent_cap),
        cluster: *recipe.implementation().cluster(),
        shielded,
    })))
}
