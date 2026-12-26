//! An interface's stated intent: the intent that the signer gives as an input, such as a multisig
//! proposal's transaction. Its value is a [`Versioned`] intent document.

use intents_spec::registry::INDEX_SEED;
use intents_spec::wire::Inputs;
use intents_spec::wire::{DocumentIdV1, DocumentKind};
use intents_spec::{version_seeds, Address, BaseType, Index, Intent, Versioned, REGISTRY_PROGRAM};

use crate::borsh::LENGTH_PREFIX;
use crate::documents::Documents;
use crate::pda::find;
use crate::EngineError;

/// The interface's stated intent with its version accounts, when it has one. A bad document fails
/// as a bad input.
pub(crate) fn stated_intent<'a>(documents: &Documents<'a>) -> Result<Option<Versioned<'a>>, EngineError> {
    let inputs = documents.interface.inputs()?;
    let position =
        inputs.iter().position(|input| input.value_type().is_ok_and(|kind| kind.base == BaseType::StatedIntent));
    let Some(input) = position.and_then(|position| u8::try_from(position).ok()).map(Index::<Inputs>::new) else {
        return Ok(None);
    };

    let bad_input = EngineError::BadInput { input: input.into() };
    let value = documents.intent.input(input.into())?.get(LENGTH_PREFIX..).ok_or(bad_input)?;
    let stated = Versioned::parse(value).map_err(|_| bad_input)?;
    Intent::parse(stated.bytes).map_err(|_| bad_input)?;

    Ok(Some(stated))
}

/// The registry's version account of `id`.
pub fn version_address(kind: DocumentKind, id: &DocumentIdV1) -> Option<Address> {
    find(&version_seeds(kind, id)?, &REGISTRY_PROGRAM).map(|derived| derived.address)
}

/// The registry's index account of `id`'s organization and name, which holds its approvals.
pub fn index_address(kind: DocumentKind, id: &DocumentIdV1) -> Option<Address> {
    let kind = [kind.code()];

    find(&[INDEX_SEED, &kind, &id.publisher.0, &id.name_hash], &REGISTRY_PROGRAM).map(|derived| derived.address)
}
