//! The text that the owner signs for a bundle: the part of each step, the rent and relay lines, and
//! the validity window. `check_render` and `check_direct` render it and return it to the verifier.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_render::{
    base58, printed_text, BundleText, ChainedText, Name, Names, OutputValues, RelayLine, RenderError, RentLine, Values,
};
use intents_spec::registry::checks::MAX_CHECKED_TEXT_LEN;
use intents_spec::registry::labels::{LABELS_SEED, OWN_BOOK_NAME_HASH};
use intents_spec::Address as SpecAddress;
use intents_spec::{MessageAge, MessageWindow, Now, StatedTimes, UnixSeconds};
use pinocchio::cpi::{set_return_data, MAX_RETURN_DATA};

use crate::error::RegistryError;
use crate::state::labels::{self, LabelsAccount};
use crate::state::{spec_address, MaybeCreated};
use crate::verify::chain::PassedAccounts;
use crate::verify::nested::{self, CheckedCall};

const _: () = assert!(MAX_CHECKED_TEXT_LEN == MAX_RETURN_DATA);

/// What one step's part renders from. The principal's book labels the step's message and its nested
/// text, as the planner renders them.
pub(super) struct StepPart<'s, 'a> {
    pub recipe: &'s Recipe<'a>,
    pub nested: &'s [CheckedCall<'s>],
    pub outputs: &'s [u8],
    pub chained: &'s [ChainedText<'s>],
    pub book: Option<&'s Address>,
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
        let chain = PassedAccounts::borrow(self.text_accounts)?;

        let book = own_book(&chain, self.book, self.principal)?;
        let book = book.as_ref().map(labels::list).transpose()?;
        let principal_label = book.and_then(|book| book.label_of(self.principal)).map(printed_text);
        let derived = names(self.recipe, &chain)?;
        let names = Names { book, derived: &derived };
        let nested = nested::text(self.nested, names, &chain)?;
        let values = Values {
            recipe: self.recipe,
            chain: &chain,
            outputs: OutputValues::Stated(self.outputs),
            nested: nested.as_deref(),
            names,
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
    bundle.finish(relay, window, &mut text).map_err(not_rendered)?;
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

/// The principal's own book, or `None` when the step names no book or nobody created it yet.
fn own_book(chain: &PassedAccounts<'_>, book: Option<&Address>, owner: &SpecAddress) -> Result<Option<LabelsAccount>> {
    let Some(book) = book else { return Ok(None) };
    let address = SpecAddress(*book.as_array());
    let view = *chain.view(&address).ok_or(RegistryError::WrongLabelBook)?;
    let MaybeCreated::Existing(account) = MaybeCreated::<LabelsAccount>::load(view)? else {
        require!(own_book_address(owner) == Some(address), RegistryError::WrongLabelBook);

        return Ok(None);
    };

    // `add_labels` creates a book only at the PDA of its owner and name hash, so these fields name it.
    let list = labels::list(&account)?;
    let own = list.header.owner == *owner && list.header.name_hash == OWN_BOOK_NAME_HASH;
    require!(own, RegistryError::WrongLabelBook);

    Ok(Some(account))
}

fn own_book_address(owner: &SpecAddress) -> Option<SpecAddress> {
    intents_engine::find_program_address(&[LABELS_SEED, &owner.0, &OWN_BOOK_NAME_HASH], &spec_address(&crate::ID))
}

pub(super) fn not_rendered(error: RenderError) -> anchor_lang::Error {
    msg!("render: {:?}", error);

    RegistryError::BadMessage.into()
}
