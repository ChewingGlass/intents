use intents_engine::{Chain, Payers, Recipe, Resolution};
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Intent, RecipeKind};

use crate::labels::book_names;
use crate::nested::{NestedText, NestingStep};
use crate::plan::organization;
use crate::shielded::{self};
use crate::PlanError;
use intents_render::{Column, MessagePart, Name, NameSource, Values};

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
    let intent = Intent::parse(verify.intent).map_err(|_| VerifyError::BadExecute(verify.position))?;
    let interface_version = account(verify, INTERFACE_VERSION)?;
    let implementation_version = account(verify, IMPLEMENTATION_VERSION)?;

    let (Some(interface), Some(implementation), Some(chained)) =
        (chain.account(&interface_version), chain.account(&implementation_version), verify.chained_texts(chain)?)
    else {
        let sources = verify.chained.iter().map(|source| source.interface_version);

        return Ok(Part::Missing([interface_version, implementation_version].into_iter().chain(sources).collect()));
    };

    let interface = document(&interface_version, &interface, DocumentKind::Interface, intent.interface())?;
    let implementation =
        document(&implementation_version, &implementation, DocumentKind::Implementation, intent.implementation())?;
    let whole = whole.ok_or(VerifyError::BadExecute(verify.position))?;
    let mut recipe = verify.recipe(interface, implementation, whole, payers)?;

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
    let nesting = NestingStep { recipe: &recipe, outputs: verify.outputs, calls: &verify.nested };
    let nested = match nesting.text(chain, &names, labeled.column)? {
        NestedText::Missing(addresses) => return Ok(Part::Missing(addresses)),
        NestedText::Rendered(nested) => nested.text,
    };

    let values = Values {
        outputs: verify.outputs,
        nested: nested.as_deref(),
        names: &names,
        chained: &chained,
        ..Values::new(&recipe, chain)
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

/// One step of an `execute`: its intent, its rent payer, and the instruction data of each
/// `execute` that it stores or approves.
pub struct PassedStep<'a> {
    pub intent: &'a [u8],
    pub rent_payer: Address,
    pub nested: Vec<&'a [u8]>,
    pub chained: Vec<ChainedInputV1>,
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
    Ok(PassedStep {
        intent: verify.intent,
        rent_payer: account(verify, RENT_PAYER)?,
        nested: verify.nested.clone(),
        chained: verify.chained_inputs(),
    })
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
