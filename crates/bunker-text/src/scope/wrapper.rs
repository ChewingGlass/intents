//! A `wrapper:` rule permits one implementation version that checks its stated inner intent itself,
//! as a guard program does. For an intent whose own implementation a `wrapper:` entry permits, the
//! bunker skips its scope check of the stated intent's implementation, and only that. A stated
//! flow's steps, each witness and every other version account are still checked.

use sdp_intents_spec::wire::DocumentIdV1;
use sdp_intents_spec::{BaseType, Intent, Interface, SpecError};

/// A stated intent input holds the document after a borsh `u32` length, as the registry reads it
/// (`sdp_intents_engine`, `stated.rs`).
const LENGTH_PREFIX: usize = 4;

/// The implementation of the intent that `intent` states, or `None` when its interface takes no
/// stated intent. `interface` is the published document of the interface of `intent`.
pub fn stated_implementation(interface: &[u8], intent: &[u8]) -> Result<Option<DocumentIdV1>, SpecError> {
    let inputs = Interface::parse_published(interface)?.inputs()?;
    let stated =
        inputs.iter().position(|input| input.value_type().is_ok_and(|kind| kind.base == BaseType::StatedIntent));
    let Some(position) = stated else { return Ok(None) };

    let position = u8::try_from(position).map_err(|_| SpecError::BadIndex)?;
    let document = Intent::parse(intent)?.input(position)?.get(LENGTH_PREFIX..).ok_or(SpecError::OutOfBounds)?;

    Ok(Some(*Intent::parse(document)?.implementation()))
}
