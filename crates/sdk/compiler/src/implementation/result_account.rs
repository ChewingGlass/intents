//! The result account: the one writable account of a builder's call. The builder writes its result
//! into it, and its address is the PDA `["result", {payers.rent}]` of the builder program.

use intents_spec::builder::RESULT_SEED;
use intents_spec::{AccountV1, AddressSource, Encoding, Implementation, PayerRole, Segment, SpecError, ValueRef};

use super::Build;
use crate::diagnostic::{Code, Diagnostic};

impl Build<'_, '_> {
    /// Reads the compiled document, so it runs after `write`, which reports a document that does
    /// not parse.
    pub(super) fn check_result_account(&mut self, bytes: &[u8], pointer: &str) {
        let Ok(view) = Implementation::parse(bytes) else {
            return;
        };

        let result = view.accounts().ok().and_then(|accounts| accounts.iter().position(AccountV1::result));
        let Some(position) = result else {
            return;
        };

        if !is_result_pda(&view, position).unwrap_or(false) {
            self.sink.push(
                Diagnostic::new(
                    Code::ResultAccount,
                    &format!("{pointer}/recipe/accounts/{position}/address"),
                    "the result account is not the PDA `[\"result\", {payers.rent}]` of the builder program",
                )
                .help("write the seeds `{ \"value\": \"result\", \"encoding\": \"utf8\" }` and `{ \"value\": \"{payers.rent}\", \"encoding\": \"address\" }`, under the recipe's `program`"),
            );
        }
    }
}

fn is_result_pda(view: &Implementation<'_>, position: usize) -> Result<bool, SpecError> {
    let account = view.accounts()?.get(position).ok_or(SpecError::OutOfBounds)?;
    let AddressSource::Pda { program, seeds, .. } = account.address()? else {
        return Ok(false);
    };

    let rent_payer = Segment::reference(ValueRef::Payer(PayerRole::Rent), Encoding::Address);
    let seeds_fit = match view.seeds_in(seeds)? {
        [first, second] => is_result_seed(view, first.decode()?)? && second.decode()? == rent_payer,
        _ => false,
    };

    Ok(seeds_fit && program == builder_program(view)?)
}

fn is_result_seed(view: &Implementation<'_>, seed: Segment) -> Result<bool, SpecError> {
    match seed {
        Segment::Literal { bytes, .. } => Ok(view.text(bytes)? == RESULT_SEED),
        Segment::Reference { .. } | Segment::AccountBytes { .. } => Ok(false),
    }
}

/// The builder program as a PDA names it: the address of the call's program account.
fn builder_program(view: &Implementation<'_>) -> Result<ValueRef, SpecError> {
    let call = view.instructions()?.first().ok_or(SpecError::BadRecipe)?;
    let program = view.accounts()?.get(usize::from(u8::from(call.program))).ok_or(SpecError::OutOfBounds)?;

    match program.address()? {
        AddressSource::Static { address, .. } => Ok(ValueRef::ImplementationAddress(address)),
        AddressSource::Value { .. }
        | AddressSource::Pda { .. }
        | AddressSource::Ata { .. }
        | AddressSource::AccountBytes { .. } => Err(SpecError::BadRecipe),
    }
}
