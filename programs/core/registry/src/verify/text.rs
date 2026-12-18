//! The text that the owner signs for a bundle: the part of each step, the rent and relay lines, and
//! the validity window. `check_render` and `check_direct` render it and compare it byte for byte
//! with the text that the verifier passes.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{Chain, Recipe};
use intents_render::{
    base58, bundle_text, printable, printed_text, Name, NameSource, Publisher, RelayLine, RenderError, RentLine,
    StepText, Values,
};
use intents_spec::registry::labels::{repeats_a_label, Labels, LABELS_SEED, OWN_BOOK_NAME_HASH};
use intents_spec::{account_fixed, Address as SpecAddress};
use intents_spec::{MessageAge, MessageWindow};

use crate::error::RegistryError;
use crate::intent_args::LabelHints;
use crate::state::organization::OrganizationV1;
use crate::state::{owned_data, spec_address};
use crate::verify::chain::PassedAccounts;
use crate::verify::nested::{NestedIntentAccounts, UncheckedOutputs};
use crate::verify::stated::StatedText;

/// What one step's part renders from. The principal's book labels every message of the step, the
/// nested ones too, as the planner renders them.
pub(super) struct StepPart<'s, 'a> {
    pub recipe: &'s Recipe<'a>,
    pub nested: &'s NestedIntentAccounts<'a>,
    pub outputs: &'s [u8],
    pub labels: Option<&'s LabelHints<'s>>,
    pub principal: &'s SpecAddress,
    /// Every account that the verifier passes. The accounts that only the text reads, such as the
    /// publisher's organization and the label book, follow the accounts of the calls.
    pub text_accounts: &'s [AccountView],
}

/// One step's text as owned strings. `rent` is set when the principal pays the step's rent.
pub(super) struct RenderedStep {
    part: String,
    rent: Option<RentPayment>,
}

struct RentPayment {
    lamports: u64,
    payer: String,
}

impl StepPart<'_, '_> {
    /// The step's part, with the `Rent:` line when `rent_payer` is the principal and `rent_cap` is
    /// not zero. The output intents are checked with `Refused`, as the scope requires.
    #[inline(never)]
    pub fn render(&self, rent_payer: &SpecAddress, rent_cap: u64) -> Result<RenderedStep> {
        let chain = PassedAccounts::borrow(self.text_accounts)?;

        // The signer's labels come first, so that they win over a derived name.
        let book = book_names(&chain, self.labels, self.principal)?;
        let principal_label =
            book.iter().find(|name| name.address == *self.principal).map(|name| printed_text(&name.label));
        let labeled: Vec<Name> = book.into_iter().chain(names(self.recipe, &chain)?).collect();
        let intents =
            self.nested.check_output_intents(self.recipe, self.outputs, &labeled, UncheckedOutputs::Refused)?;
        let stated_intent = self
            .nested
            .check_stated(self.recipe, StatedText::Rendered { names: &labeled, text_accounts: self.text_accounts })?;
        let organization = organization_name(self.text_accounts, &self.recipe.implementation().id().publisher)?;
        let values = Values {
            recipe: self.recipe,
            chain: &chain,
            outputs: self.outputs,
            intents: &intents,
            stated_intent: stated_intent.as_deref(),
            names: &labeled,
        };
        let part = values.message(&organization).map_err(not_rendered)?.text();

        let pays_rent = rent_payer == self.principal && rent_cap != 0;
        let payer = principal_label.unwrap_or_else(|| base58(self.principal));
        let rent = pays_rent.then_some(RentPayment { lamports: rent_cap, payer });

        Ok(RenderedStep { part, rent })
    }
}

impl RenderedStep {
    fn text(&self) -> StepText<'_> {
        let rent = self.rent.as_ref().map(|rent| RentLine { lamports: rent.lamports, payer: &rent.payer });

        StepText { part: &self.part, rent }
    }
}

/// The window from `issued_at` to `expires_at`, which must hold now and be no longer than
/// `maximum`.
pub(super) fn window(issued_at: u64, expires_at: u64, maximum: MessageAge) -> Result<MessageWindow> {
    let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| RegistryError::IntentExpired)?;

    Ok(MessageWindow::new(issued_at, expires_at, now, maximum).map_err(|_| RegistryError::IntentExpired)?)
}

/// Fails unless `signed` is the bundle text of `steps`, byte for byte.
pub(super) fn compare(
    principal: &SpecAddress,
    steps: &[RenderedStep],
    relay: Option<RelayLine<'_>>,
    window: MessageWindow,
    signed: &[u8],
) -> Result<()> {
    let steps: Vec<StepText<'_>> = steps.iter().map(RenderedStep::text).collect();
    let rendered = bundle_text(principal, &steps, relay, &window.text()).map_err(not_rendered)?;
    require!(rendered.as_bytes() == signed, RegistryError::TextDiffers);

    Ok(())
}

/// The implementation's names. Each address derives here, so each label comes from the approved
/// document.
fn names(recipe: &Recipe<'_>, chain: &PassedAccounts<'_>) -> Result<Vec<Name>> {
    let values = Values::new(recipe, chain);

    values.own_names().map_err(not_rendered)
}

/// The hinted entries of the principal's own book.
fn book_names(chain: &PassedAccounts<'_>, labels: Option<&LabelHints<'_>>, owner: &SpecAddress) -> Result<Vec<Name>> {
    let Some(LabelHints { book, entries: hints }) = labels else { return Ok(Vec::new()) };
    let book = SpecAddress(*book.as_array());
    require!(own_book(owner) == Some(book), RegistryError::WrongLabelHint);

    let account = chain.account(&book).ok_or(RegistryError::WrongLabelHint)?;
    let exists = *account.owner == spec_address(&crate::ID);
    require!(exists || hints.is_empty(), RegistryError::WrongLabelHint);

    let entries = match exists {
        true => {
            let labels = Labels::parse(account.data).map_err(|_| RegistryError::WrongAccount)?;
            require!(labels.header.owner == *owner, RegistryError::WrongLabelHint);

            labels.entries
        }
        false => Default::default(),
    };
    let hinted = hints
        .iter()
        .map(|hint| {
            let entry = entries.get(hint.position()).ok_or(RegistryError::WrongLabelHint)?;
            let label = entry.label().map_err(|_| RegistryError::WrongAccount)?;
            let source = NameSource::SignersBook { owner: *owner };

            Ok(Name { address: entry.address, label: label.to_owned(), source })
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
    msg!("render: {:?}", error);

    RegistryError::BadMessage.into()
}
