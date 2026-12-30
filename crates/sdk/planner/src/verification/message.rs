use intents_engine::{Chain, Payers, Recipe, Resolution};
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, IntentVersions, RecipeKind, Versioned};

use crate::labels::own_book;
use crate::nested::{NestedText, NestingStep};
use crate::shielded::{self};
use crate::PlanError;
use intents_render::{Column, MessagePart, Name, Names, OutputValues, Values};

use super::decode::{account, decode, document, indexed_instructions, versions};
use super::{
    CallBook, DecodedVerify, Part, RecipeAccounts, Rendered, Reviewer, ShieldedPart, VerifyError,
    IMPLEMENTATION_VERSION, INTERFACE_VERSION, RECIPE_ACCOUNTS, RENT_PAYER,
};
/// The book that the call names, the accounts that may own it, and who reads the text. A book's
/// owner is the call's principal, as the registry requires, or a signer of a call with no principal.
#[derive(Clone, Copy)]
pub(super) struct Labeled<'l> {
    book: Option<&'l Address>,
    owners: &'l [Address],
    principal: Option<&'l Address>,
    reviewer: Reviewer<'l>,
}

impl<'l> Labeled<'l> {
    pub(super) fn of(call: &'l CallBook, signers: &'l [Address], reviewer: Reviewer<'l>) -> Self {
        let owners = match &call.principal {
            Some(principal) => core::slice::from_ref(principal),
            None => signers,
        };

        Self { book: call.book.as_ref(), owners, principal: call.principal.as_ref(), reviewer }
    }

    /// The names that the call's text prints for the reviewer. The own labels name the principal
    /// only when the reviewer holds it.
    pub(super) fn names<'c, C: Chain>(&self, chain: &'c C, derived: &'c [Name]) -> Result<Names<'c>, VerifyError> {
        let own = self.reviewer.own(self.principal);

        Ok(Names { book: own_book(chain, self.book, self.owners)?, own, derived })
    }
}

/// Takes the implementation's accounts from the instruction of a landed call. A derived recipe
/// resolves them from the chain.
pub(super) fn state_recipe_accounts(recipe: &mut Recipe<'_>, verify: &DecodedVerify<'_>) -> Result<(), VerifyError> {
    match verify.recipe_accounts {
        RecipeAccounts::Derived => Ok(()),
        RecipeAccounts::Landed => {
            let landed = verify.accounts.iter().skip(RECIPE_ACCOUNTS).map(|meta| meta.address);

            recipe.state_table_accounts(landed).map_err(|error| PlanError::from(error).into())
        }
    }
}

/// The intent's part of the message, rendered from the documents in the version accounts and the
/// whole intent.
pub(super) fn part<C: Chain>(
    verify: &DecodedVerify<'_>,
    whole: Option<&[u8]>,
    payers: Payers<'_>,
    chain: &C,
    labeled: Labeled<'_>,
) -> Result<Part, VerifyError> {
    let book = labeled.book;
    let interface_version = account(verify, INTERFACE_VERSION)?;
    let implementation_version = account(verify, IMPLEMENTATION_VERSION)?;

    let (Some(interface), Some(implementation), Some(chained)) =
        (chain.account(&interface_version), chain.account(&implementation_version), verify.chained_texts(chain)?)
    else {
        let sources = verify.chained.iter().map(|source| source.interface_version);

        return Ok(Part::Missing([interface_version, implementation_version].into_iter().chain(sources).collect()));
    };

    let interface = document(&interface_version, &interface, DocumentKind::Interface)?;
    let implementation = document(&implementation_version, &implementation, DocumentKind::Implementation)?;
    let whole = whole.ok_or(VerifyError::BadExecute(verify.position))?;
    let mut recipe = verify.recipe(interface, implementation, whole, payers)?;

    if let Resolution::Missing(missing) = recipe.resolve(chain).map_err(PlanError::from)? {
        return Ok(Part::Missing(missing.addresses().copied().collect()));
    }

    if let Some(book) = book.filter(|book| chain.account(book).is_none()) {
        return Ok(Part::Missing(vec![*book]));
    }

    let derived = own_names(&recipe, chain)?;
    let names = labeled.names(chain, &derived)?;
    let nesting = NestingStep { recipe: &recipe, outputs: verify.outputs, calls: &verify.nested };
    let nested = match nesting.text(chain, names, Column::Message)? {
        NestedText::Missing(addresses) => return Ok(Part::Missing(addresses)),
        NestedText::Rendered(nested) => nested.text,
    };

    let values = Values {
        outputs: OutputValues::Stated(verify.outputs),
        nested: nested.as_deref(),
        names,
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

    let message = values.transaction_part().map_err(PlanError::from)?;
    recipe_part(&recipe, chain, message, verify.rent_cap)
}

/// The names of the recipe's implementation, which the message and each nested message print.
pub(super) fn own_names<C: Chain>(recipe: &Recipe<'_>, chain: &C) -> Result<Vec<Name>, VerifyError> {
    let values = Values::new(recipe, chain);

    Ok(values.own_names().map_err(PlanError::from)?)
}

/// One step of an `execute`: its intent, its version accounts, its rent payer, and each `execute`
/// that it stores or approves.
pub struct PassedStep<'a> {
    pub intent: &'a [u8],
    pub versions: IntentVersions,
    pub rent_payer: Address,
    pub nested: Vec<Versioned<'a>>,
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
        versions: versions(verify)?,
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
