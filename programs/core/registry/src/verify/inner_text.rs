//! The text of `begin_inner_intent`: the intent's part of the message, the signer's labels, and the
//! lines that a signed text adds.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{Chain, Recipe};
use intents_render::{printable, Name, NameSource, Publisher, RenderError, Values};
use intents_spec::registry::labels::{repeats_a_label, Labels, LABELS_SEED, OWN_BOOK_NAME_HASH};
use intents_spec::registry::scope::Scope;
use intents_spec::{account_fixed, Address as SpecAddress};
use intents_spec::{MessageAge, MessageWindow};
use intents_vector_text::vector_rent_block;

use crate::error::RegistryError;
use crate::instructions::BeginInnerIntentArgs;
use crate::intent_args::LabelHints;
use crate::state::organization::OrganizationV1;
use crate::state::{owned_data, spec_address};
use crate::verify::chain::PassedAccounts;
use crate::verify::nested::NestedIntentAccounts;
use crate::verify::refused;
use crate::verify::stated::StatedText;

#[inline(never)]
pub(super) fn render_part(
    recipe: &Recipe<'_>,
    nested: &NestedIntentAccounts<'_>,
    args: &BeginInnerIntentArgs<'_>,
    scope: Option<&Scope<'_>>,
    rent_payer: &SpecAddress,
) -> Result<String> {
    let own = nested.own;
    let chain = PassedAccounts::borrow(own)?;

    // The signer's labels come first, so that they win over a derived name. They apply to every
    // message of the intent, nested ones included, as the planner renders them.
    let label_owner = args.unchecked_outputs.signed_text().map(|signed| spec_address(&signed.label_owner));
    let labeled: Vec<Name> = book_names(&chain, args.labels.as_ref(), recipe, label_owner)?
        .into_iter()
        .chain(names(recipe, &chain)?)
        .collect();
    let intents = nested.check_output_intents(recipe, args.outputs, &labeled, args.unchecked_outputs)?;
    let stated_intent = nested.check_stated(recipe, StatedText::Rendered { names: &labeled })?;
    let organization = organization_name(own, &recipe.implementation().id().publisher)?;
    let values = Values {
        recipe,
        chain: &chain,
        outputs: args.outputs,
        intents: &intents,
        stated_intent: stated_intent.as_deref(),
        names: &labeled,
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

    Ok([text.as_str(), "\n\n", &rent, &window.text()].concat())
}

/// The implementation's names. Each address derives here, so each label comes from the approved
/// document.
fn names(recipe: &Recipe<'_>, chain: &PassedAccounts<'_>) -> Result<Vec<Name>> {
    let values = Values::new(recipe, chain);

    values.own_names().map_err(not_rendered)
}

fn book_names(
    chain: &PassedAccounts<'_>,
    labels: Option<&LabelHints<'_>>,
    recipe: &Recipe<'_>,
    label_owner: Option<SpecAddress>,
) -> Result<Vec<Name>> {
    let Some(LabelHints { book, entries: hints }) = labels else { return Ok(Vec::new()) };
    let book = book.as_array();

    let owner = match label_owner {
        Some(owner) => {
            require!(own_book(&owner) == Some(SpecAddress(*book)), RegistryError::WrongLabelHint);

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
            let entry = entries.get(hint.position()).ok_or(RegistryError::WrongLabelHint)?;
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
    let mut signers = recipe.present_signer_inputs().map_err(refused)?;
    let owner = signers.find_map(|signer| match signer {
        Ok(signer) if own_book(&signer) != Some(SpecAddress(*book)) => None,
        found => Some(found),
    });

    owner.ok_or(RegistryError::WrongLabelHint)?.map_err(refused)
}

fn own_book(owner: &SpecAddress) -> Option<SpecAddress> {
    intents_engine::find_program_address(&[LABELS_SEED, &owner.0, &OWN_BOOK_NAME_HASH], &spec_address(&crate::ID))
}

/// The publisher of a nested intent's implementation, with the name that its organization account
/// among `passed` holds. The address comes from the document, so the id names the real publisher.
pub(super) fn publisher(passed: &[AccountView], implementation: intents_spec::Implementation<'_>) -> Result<Publisher> {
    let address = implementation.id().publisher;

    Ok(Publisher { address, name: organization_name(passed, &address)? })
}

/// The name of the organization at `publisher`, from its account among `passed`. The registry
/// creates each organization at the address that its name derives, so the name is its own.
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
