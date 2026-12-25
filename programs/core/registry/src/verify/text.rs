//! The text that the owner signs for a bundle: the part of each step, the rent and relay lines, and
//! the validity window. `check_render` and `check_direct` render it and return it to the verifier.

use alloc::borrow::ToOwned;
use alloc::vec::Vec;
use core::num::NonZeroU64;

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_render::{
    base58, printed_text, BundleText, ChainedText, Name, NameSource, RelayLine, RenderError, RentLine, Values,
};
use intents_spec::registry::checks::MAX_CHECKED_TEXT_LEN;
use intents_spec::registry::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use intents_spec::Address as SpecAddress;
use intents_spec::{MessageAge, MessageWindow, Now, StatedTimes, UnixSeconds};
use pinocchio::cpi::{set_return_data, MAX_RETURN_DATA};

use crate::error::RegistryError;
use crate::intent_args::LabelHints;
use crate::state::labels::{self, LabelsAccount};
use crate::state::{spec_address, MaybeCreated};
use crate::verify::chain::PassedAccounts;
use crate::verify::nested::{self, CheckedCall};
use crate::verify::registry::ResolvedRecipe;

const _: () = assert!(MAX_CHECKED_TEXT_LEN == MAX_RETURN_DATA);

/// What one step's part renders from. The principal's book labels the step's message and its nested
/// text, as the planner renders them.
pub(super) struct StepPart<'s, 'a> {
    pub resolved: &'s ResolvedRecipe<'a>,
    pub nested: &'s [CheckedCall<'s>],
    pub outputs: &'s [u8],
    pub chained: &'s [ChainedText<'s>],
    pub labels: Option<&'s LabelHints<'s>>,
    pub principal: &'s SpecAddress,
    /// Every account that the verifier passes. The accounts that only the text reads, such as the
    /// label book, follow the accounts of the calls.
    pub text_accounts: &'s [AccountView],
}

impl StepPart<'_, '_> {
    /// Writes the step's part into the bundle's text, with the `Rent:` line when the principal pays
    /// at most `rent` for it.
    #[inline(never)]
    pub fn write(&self, bundle: &mut BundleText, text: &mut Vec<u8>, rent: Option<NonZeroU64>) -> Result<()> {
        let recipe = self.resolved.recipe();
        let chain = PassedAccounts::borrow(self.text_accounts)?;

        // The signer's labels come first, so that they win over a derived name.
        let book = book_names(&chain, self.labels, self.principal)?;
        let principal_label =
            book.iter().find(|name| name.address == *self.principal).map(|name| printed_text(&name.label));
        let labeled: Vec<Name> = book.into_iter().chain(names(recipe, &chain)?).collect();
        let nested = nested::text(self.nested, &labeled, &chain)?;
        let values = Values {
            recipe,
            chain: &chain,
            outputs: self.outputs,
            nested: nested.as_deref(),
            names: &labeled,
            chained: self.chained,
        };
        let body = bundle.start_step(values.implementation_line().map_err(not_rendered)?, text);
        values.body_into(text).map_err(not_rendered)?;

        let payer = rent.map(|_| principal_label.unwrap_or_else(|| base58(self.principal)));
        let rent = rent.zip(payer.as_deref()).map(|(lamports, payer)| RentLine { lamports: lamports.get(), payer });
        bundle.end_step(body, rent, text);

        Ok(())
    }
}

/// The window from `issued_at` to `expires_at`, which must hold now and be no longer than
/// `maximum`.
pub(super) fn window(issued_at: u64, expires_at: u64, maximum: MessageAge) -> Result<MessageWindow> {
    let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| RegistryError::IntentExpired)?;
    let stated = StatedTimes { issued_at: UnixSeconds(issued_at), expires_at: UnixSeconds(expires_at) };

    Ok(MessageWindow::new(stated, Now(UnixSeconds(now)), maximum).map_err(|_| RegistryError::IntentExpired)?)
}

/// Ends the bundle's text with the relay line and the window, and returns it to the verifier as
/// return data. The verifier checks the owner's signature over it.
pub(super) fn hand_back(
    bundle: BundleText,
    mut text: Vec<u8>,
    relay: Option<RelayLine<'_>>,
    window: MessageWindow,
) -> Result<()> {
    bundle.finish(relay, &window.text(), &mut text).map_err(not_rendered)?;
    require!(text.len() <= MAX_CHECKED_TEXT_LEN, RegistryError::TextTooLong);
    set_return_data(&text);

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
    let address = SpecAddress(*book.as_array());
    let view = *chain.view(&address).ok_or(RegistryError::WrongLabelHint)?;
    let MaybeCreated::Existing(account) = MaybeCreated::<LabelsAccount>::load(view)? else {
        require!(hints.is_empty() && own_book(owner) == Some(address), RegistryError::WrongLabelHint);

        return Ok(Vec::new());
    };

    // `add_labels` creates a book only at the PDA of its owner and name hash, so these fields name it.
    let list = labels::list(&account)?;
    let own = list.header.owner == *owner && list.header.name_hash == OWN_BOOK_NAME_HASH;
    require!(own, RegistryError::WrongLabelHint);

    let hinted = hints
        .iter()
        .map(|hint| {
            let entry = list.entries.get(hint.position()).ok_or(RegistryError::WrongLabelHint)?;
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

    Ok(hinted)
}

fn own_book(owner: &SpecAddress) -> Option<SpecAddress> {
    intents_engine::find_program_address(&[LABELS_SEED, &owner.0, &OWN_BOOK_NAME_HASH], &spec_address(&crate::ID))
}

pub(super) fn not_rendered(error: RenderError) -> anchor_lang::Error {
    msg!("render: {:?}", error);

    RegistryError::BadMessage.into()
}
