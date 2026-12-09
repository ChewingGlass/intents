use sdp_intents_engine::{Chain, Payers, Recipe, Resolution};
use sdp_intents_spec::builder::StepIntent;
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::{Address, Intent, RecipeKind};

use crate::labels::book_names;
use crate::plan::organization;
use crate::shielded::{self};
use crate::stated::{stated_message, StatedMessage};
use crate::witness::{decode_witnesses, DecodedWitness};
use crate::PlanError;
use sdp_intents_engine::{intent_output, CheckedBy};
use sdp_intents_render::{intent_outputs, Column, MessagePart, Name, NameSource, NestedChecks, Publisher, Values};
use sdp_intents_spec::builder::IndexedInstructions;

use super::decode::{account, document};
use super::{
    DecodedVerify, Part, RecipeAccounts, Rendered, ShieldedPart, VerifyError, IMPLEMENTATION_VERSION,
    INTERFACE_VERSION, TABLE,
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
            let landed: Vec<Address> =
                verify.instruction.accounts.iter().skip(TABLE).map(|meta| meta.address).collect();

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
    let nested = decode_witnesses(verify.nested).ok_or(VerifyError::BadBeginIntent(verify.position))?;
    let expected = intent_outputs(&recipe, verify.outputs).map_err(PlanError::from)?;
    let rendering = Rendering { names: &names, column: labeled.column, outputs: &expected };
    let intents = match witness_messages(verify, &nested, chain, rendering)? {
        Witnessed::Missing(addresses) => return Ok(Part::Missing(addresses)),
        Witnessed::Rendered(messages) => messages,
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
        unbound: 0,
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

/// The accounts that the witnesses' messages still need, or the messages in order.
pub(super) enum Witnessed {
    Missing(Vec<Address>),
    Rendered(Vec<String>),
}

/// The outer message's names, and the column that a witness renders in: its implementation's
/// message, or its interface's display for a history title. `outputs` are the outer intent's
/// intent outputs, which show what checks each witness when it runs.
#[derive(Clone, Copy)]
pub(super) struct Rendering<'n> {
    pub(super) names: &'n [Name],
    pub(super) column: Column,
    pub(super) outputs: &'n [[u8; 32]],
}

/// A witness's rendering, with what checks its instructions when they run.
#[derive(Clone, Copy)]
struct WitnessRendering<'n> {
    rendering: Rendering<'n>,
    checks: NestedChecks,
}

/// Each witness's message, or its display, with the outer message's names. `begin_intent` checks
/// each witness against its intent output, so the verifier only renders it, from the witness's
/// documents and accounts.
pub(super) fn witness_messages<C: Chain>(
    verify: &DecodedVerify<'_>,
    nested: &crate::witness::DecodedNested<'_>,
    chain: &C,
    rendering: Rendering<'_>,
) -> Result<Witnessed, VerifyError> {
    let bad = || VerifyError::BadBeginIntent(verify.position);
    let mut witnesses = witness_accounts(&verify.instruction.accounts, nested).ok_or_else(bad)?;
    let mut missing = Vec::new();
    let mut messages = Vec::new();

    for (at, witness) in nested.witnesses.iter().enumerate() {
        let (own, tail) = witnesses.split_at_checked(witness.accounts_len).ok_or_else(bad)?;
        witnesses = tail;
        let checks = match (rendering.column, rendering.outputs.get(at)) {
            (Column::Display, _) => NestedChecks::Own,
            (Column::Message | Column::BareMessage | Column::LegacyMessage, Some(output)) => {
                witness_checks(witness, own, output, verify.position)?
            }
            (Column::Message | Column::BareMessage | Column::LegacyMessage, None) => return Err(bad()),
        };
        let shown = WitnessRendering { rendering, checks };

        match witness_message(witness, own, chain, verify.position, shown)? {
            Witnessed::Missing(addresses) => missing.extend(addresses),
            Witnessed::Rendered(rendered) => messages.extend(rendered),
        }
    }

    Ok(if missing.is_empty() { Witnessed::Rendered(messages) } else { Witnessed::Missing(missing) })
}

fn witness_accounts<'a>(
    accounts: &'a [crate::AccountMeta],
    nested: &crate::witness::DecodedNested<'_>,
) -> Option<&'a [crate::AccountMeta]> {
    let total: usize = nested.witnesses.iter().map(|witness| witness.accounts_len).sum();
    let end = accounts.len().checked_sub(nested.stated_accounts())?;

    accounts.get(end.checked_sub(total)?..end)
}

pub struct WitnessedRequest<'a> {
    pub intent: &'a [u8],
    pub rent_payer: Address,
}

/// Reads the intent and payer that each output witness names.
pub fn witnessed_requests(instruction: &crate::Instruction) -> Result<Vec<WitnessedRequest<'_>>, VerifyError> {
    let bad = || VerifyError::BadBeginIntent(0);
    let args = sdp_intents_spec::verify_args::VerifyArgsView::parse(&instruction.data).map_err(|_| bad())?;
    let nested = decode_witnesses(args.nested).ok_or_else(bad)?;
    let mut accounts = witness_accounts(&instruction.accounts, &nested).ok_or_else(bad)?;

    nested
        .witnesses
        .into_iter()
        .map(|witness| {
            let (own, tail) = accounts.split_at_checked(witness.accounts_len).ok_or_else(bad)?;
            accounts = tail;
            let rent_payer =
                own.get(WITNESS_FIXED_ACCOUNTS.saturating_add(witness.rent_payer)).ok_or_else(bad)?.address;

            Ok(WitnessedRequest { intent: witness.intent, rent_payer })
        })
        .collect()
}

/// The two indexes and the two versions come before a witness's other accounts.
const WITNESS_INTERFACE_VERSION: usize = 2;
const WITNESS_IMPLEMENTATION_VERSION: usize = 3;
const WITNESS_FIXED_ACCOUNTS: usize = 4;

/// What checks a witness's instructions when they run: the witness itself when its intent output
/// binds it, or else nothing. `begin_intent` refuses an output that binds neither.
fn witness_checks(
    witness: &DecodedWitness<'_>,
    accounts: &[crate::AccountMeta],
    output: &[u8; 32],
    position: usize,
) -> Result<NestedChecks, VerifyError> {
    let bad = || VerifyError::BadBeginIntent(position);
    let indexed = accounts.get(WITNESS_FIXED_ACCOUNTS..).ok_or_else(bad)?;
    let address = |index: u8| indexed.get(usize::from(index)).map(|meta| meta.address).ok_or_else(bad);
    let instructions = IndexedInstructions::parse(witness.instructions)
        .map_err(|_| bad())?
        .map(|instruction| {
            let instruction = instruction.map_err(|_| bad())?;
            let metas = instruction.accounts.iter().map(|meta| {
                Ok(crate::AccountMeta { address: address(meta.account)?, role: meta.role().map_err(|_| bad())? })
            });

            Ok(crate::Instruction {
                program: address(instruction.program)?,
                accounts: metas.collect::<Result<Vec<_>, VerifyError>>()?,
                data: instruction.data.to_vec(),
            })
        })
        .collect::<Result<Vec<_>, VerifyError>>()?;
    let form_hash = crate::witness::message_form_hash(&instructions)?;

    let steps = crate::witness::decode_steps(witness.steps).ok_or_else(bad)?;
    let tagged: Vec<&[u8]> = steps.iter().map(|step| step.intent).collect();
    let checked_by = match tagged.is_empty() {
        true => CheckedBy::Intent(witness.intent),
        false => CheckedBy::Flow { intent: witness.intent, steps: &tagged },
    };

    match intent_output(&form_hash, &checked_by).map_err(PlanError::from)? == *output {
        true => Ok(NestedChecks::Own),
        false => Ok(NestedChecks::Nothing),
    }
}

fn witness_message<C: Chain>(
    witness: &DecodedWitness<'_>,
    accounts: &[crate::AccountMeta],
    chain: &C,
    position: usize,
    rendering: WitnessRendering<'_>,
) -> Result<Witnessed, VerifyError> {
    let address =
        |index: usize| accounts.get(index).map(|meta| meta.address).ok_or(VerifyError::BadBeginIntent(position));
    let rent_payer = address(WITNESS_FIXED_ACCOUNTS.saturating_add(witness.rent_payer))?;
    let payers = Payers { fee: &rent_payer, rent: &rent_payer };
    let own = WitnessedIntent { intent: witness.intent, outputs: witness.outputs, fixed: 0 };

    if witness.steps.is_empty() {
        return Ok(match witness_part(&own, accounts, payers, chain, position, rendering)? {
            PartText::Missing(addresses) => Witnessed::Missing(addresses),
            PartText::Rendered(part) => Witnessed::Rendered(vec![part.nested_text()]),
            PartText::Displayed(text) => Witnessed::Rendered(vec![text]),
        });
    }

    let steps = crate::witness::decode_steps(witness.steps).ok_or(VerifyError::BadBeginIntent(position))?;
    let flow_version = address(WITNESS_IMPLEMENTATION_VERSION)?;
    let Some(flow_account) = chain.account(&flow_version) else {
        return Ok(Witnessed::Missing(vec![flow_version]));
    };

    let flow_intent = Intent::parse(witness.intent).map_err(|_| VerifyError::BadBeginIntent(position))?;
    let flow_document =
        document(&flow_version, &flow_account, DocumentKind::Implementation, flow_intent.implementation())?;
    let step_intents = steps
        .iter()
        .zip(0u8..)
        .map(|(step, step_position)| {
            let tagged = StepIntent::read_tagged(step.intent).map_err(|_| VerifyError::BadBeginIntent(position))?;

            sdp_intents_render::stated_step_intent(flow_document, witness.intent, step_position, tagged)
                .map_err(|_| VerifyError::BadBeginIntent(position))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let parts = steps
        .iter()
        .zip(&step_intents)
        .map(|(step, intent)| {
            let step = WitnessedIntent {
                intent,
                outputs: step.outputs,
                fixed: WITNESS_FIXED_ACCOUNTS.saturating_add(step.fixed),
            };

            witness_part(&step, accounts, payers, chain, position, rendering)
        })
        .chain([witness_part(&WitnessedIntent { outputs: &[], ..own }, accounts, payers, chain, position, rendering)])
        .collect::<Result<Vec<_>, _>>()?;

    let missing: Vec<Address> = parts.iter().filter_map(PartText::missing).flatten().copied().collect();

    if !missing.is_empty() {
        return Ok(Witnessed::Missing(missing));
    }

    let text = match rendering.rendering.column {
        Column::Message | Column::BareMessage | Column::LegacyMessage => {
            let mut steps: Vec<MessagePart> = parts.into_iter().filter_map(PartText::part).collect();
            let flow = steps.pop().ok_or(VerifyError::BadBeginIntent(position))?;

            sdp_intents_render::flow_text(&flow, &steps)
        }
        Column::Display => {
            let mut texts: Vec<String> = parts.into_iter().filter_map(PartText::display).collect();
            let flow = texts.pop().ok_or(VerifyError::BadBeginIntent(position))?;
            let steps: Vec<String> = (1usize..).zip(&texts).map(|(number, step)| format!("{number}: {step}")).collect();

            format!("{flow}: {}", steps.join(", then "))
        }
    };

    Ok(Witnessed::Rendered(vec![text]))
}

/// The message part or the display of a witness, or of a step of a witnessed flow, or the accounts
/// that it still needs.
enum PartText {
    Missing(Vec<Address>),
    Rendered(MessagePart),
    Displayed(String),
}

impl PartText {
    fn missing(&self) -> Option<&[Address]> {
        match self {
            Self::Missing(addresses) => Some(addresses),
            Self::Rendered(_) | Self::Displayed(_) => None,
        }
    }

    fn part(self) -> Option<MessagePart> {
        match self {
            Self::Rendered(part) => Some(part),
            Self::Missing(_) | Self::Displayed(_) => None,
        }
    }

    fn display(self) -> Option<String> {
        match self {
            Self::Displayed(text) => Some(text),
            Self::Missing(_) | Self::Rendered(_) => None,
        }
    }
}

/// A witness, or a step of a witnessed flow: its intent, its outputs, and where its two indexes and
/// two versions start in the witness's accounts.
#[derive(Clone, Copy)]
struct WitnessedIntent<'d> {
    intent: &'d [u8],
    outputs: &'d [u8],
    fixed: usize,
}

/// The intent's nested text, or its display, with the outer message's names.
fn witness_part<C: Chain>(
    witnessed: &WitnessedIntent<'_>,
    accounts: &[crate::AccountMeta],
    payers: Payers<'_>,
    chain: &C,
    position: usize,
    shown: WitnessRendering<'_>,
) -> Result<PartText, VerifyError> {
    let rendering = shown.rendering;
    let address =
        |index: usize| accounts.get(index).map(|meta| meta.address).ok_or(VerifyError::BadBeginIntent(position));
    let intent = Intent::parse(witnessed.intent).map_err(|_| VerifyError::BadBeginIntent(position))?;
    let interface_version = address(witnessed.fixed.saturating_add(WITNESS_INTERFACE_VERSION))?;
    let implementation_version = address(witnessed.fixed.saturating_add(WITNESS_IMPLEMENTATION_VERSION))?;

    let (Some(interface), Some(implementation)) =
        (chain.account(&interface_version), chain.account(&implementation_version))
    else {
        return Ok(PartText::Missing(vec![interface_version, implementation_version]));
    };

    let interface = document(&interface_version, &interface, DocumentKind::Interface, intent.interface())?;
    let implementation =
        document(&implementation_version, &implementation, DocumentKind::Implementation, intent.implementation())?;
    let mut recipe = Recipe::parse(interface, implementation, witnessed.intent, payers).map_err(PlanError::from)?;
    let flow = recipe.implementation().recipe().map_err(PlanError::from)? == RecipeKind::Flow;

    if !flow {
        if let Resolution::Missing(missing) = recipe.resolve(chain).map_err(PlanError::from)? {
            return Ok(PartText::Missing(missing.addresses().copied().collect()));
        }
    }

    let values = Values { outputs: witnessed.outputs, names: rendering.names, ..Values::new(&recipe, chain) };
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
        | RecipeKind::Flow
        | RecipeKind::Read
        | RecipeKind::RemoteOutputs => None,
    };

    Ok(Part::Rendered(Box::new(Rendered {
        part: message.with_rent_cap(rent_cap),
        cluster: *recipe.implementation().cluster(),
        shielded,
    })))
}
