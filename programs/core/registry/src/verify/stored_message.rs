//! The message that a recipe stores for its stated intent, such as a multisig's vault transaction.
//! The implementation declares which instruction holds it (`intents_spec::StoredMessage`). It must
//! hold one instruction, which calls the registry with the exact data of the nested call.
//!
//! The accounts of that instruction are not checked. `execute` checks each account again when it
//! runs, so a wrong account makes the stored call fail.

use anchor_lang::prelude::*;
use intents_engine::Recipe;
use intents_spec::invocation::cursor::ByteCursor;

use crate::error::RegistryError;
use crate::verify::nested::NestedCall;
use crate::verify::refused;
use crate::verify::span::SpanInstruction;

const ADDRESS_LEN: usize = 32;

/// Fails unless each message that `built` stores holds only the nested call, and there is at least
/// one. A recipe with no stated intent stores none.
pub fn check(recipe: &Recipe<'_>, nested: &[NestedCall<'_>], built: &[SpanInstruction<'_>]) -> Result<()> {
    if recipe.stated_intent().map_err(refused)?.is_none() {
        return Ok(());
    }

    let [nested] = nested else { return Err(RegistryError::WrongNestedIntent.into()) };
    let declared = recipe.stored_message().map_err(refused)?.ok_or(RegistryError::WrongStoredMessage)?;
    let mut stores = built
        .iter()
        .filter(|call| call.program == declared.program && call.data.starts_with(declared.data_prefix))
        .map(|call| call.data.get(declared.offset..).and_then(length_prefixed))
        .peekable();

    let some = stores.peek().is_some();
    let conforms = |message: Option<&[u8]>| message.and_then(only_call_data) == Some(nested.data());
    require!(some && stores.all(conforms), RegistryError::WrongStoredMessage);

    Ok(())
}

fn length_prefixed(bytes: &[u8]) -> Option<&[u8]> {
    ByteCursor::new(bytes, ()).u32_vec().ok()
}

/// The data of the one instruction of `message`, when that instruction calls the registry and the
/// message holds nothing after its lookups.
///
/// allow-verbose: the compact message is three counts (`u8`), the keys (`u8` count, 32 bytes each),
/// the instructions (`u8` count, each a program index `u8`, a `u8`-length list of account indexes
/// and `u16`-length data), then the lookups (`u8` count, each a table and two `u8`-length lists).
fn only_call_data(message: &[u8]) -> Option<&[u8]> {
    let read = || -> core::result::Result<_, ()> {
        let mut cursor = ByteCursor::new(message, ());
        cursor.skip(3)?;
        let key_count = usize::from(cursor.byte()?);
        let keys = cursor.take(key_count.checked_mul(ADDRESS_LEN).ok_or(())?)?;

        let one_instruction = cursor.byte()? == 1;
        let program = usize::from(cursor.byte()?);
        skip_u8_list(&mut cursor)?;
        let data = cursor.u16_vec()?;

        let lookups = cursor.byte()?;
        (0..lookups).try_for_each(|_| {
            cursor.skip(ADDRESS_LEN)?;
            skip_u8_list(&mut cursor)?;

            skip_u8_list(&mut cursor)
        })?;

        let calls_registry = keys.as_chunks::<ADDRESS_LEN>().0.get(program) == Some(&crate::ID.to_bytes());
        let whole = one_instruction && cursor.rest().is_empty();

        Ok((calls_registry && whole).then_some(data))
    };

    read().ok().flatten()
}

fn skip_u8_list(cursor: &mut ByteCursor<'_, ()>) -> core::result::Result<(), ()> {
    let len = cursor.byte()?;

    cursor.skip(usize::from(len))
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    const DATA: [u8; 3] = [7, 8, 9];

    /// A message of `instructions`, whose keys are the vault, the registry and another program.
    fn message(instructions: &[(u8, &[u8])], lookups: &[u8]) -> Vec<u8> {
        let calls = instructions.iter().flat_map(|(program, data)| {
            let len = u16::try_from(data.len()).unwrap().to_le_bytes();

            [&[*program, 2, 0, 0][..], &len, data].concat()
        });

        [1u8, 1, 0, 3]
            .into_iter()
            .chain([5; 32])
            .chain(crate::ID.to_bytes())
            .chain([6; 32])
            .chain([u8::try_from(instructions.len()).unwrap()])
            .chain(calls)
            .chain(lookups.iter().copied())
            .collect()
    }

    #[test]
    fn a_message_with_one_registry_call_gives_its_data() {
        let table = [&[1][..], &[4; 32], &[1, 0], &[2, 1, 2]].concat();

        assert_eq!(only_call_data(&message(&[(1, &DATA)], &[0])), Some(&DATA[..]));
        assert_eq!(only_call_data(&message(&[(1, &DATA)], &table)), Some(&DATA[..]));
    }

    #[test]
    fn a_message_of_another_form_gives_nothing() {
        let bad = [
            message(&[], &[0]),
            message(&[(1, &DATA), (2, &[])], &[0]),
            message(&[(2, &[]), (1, &DATA)], &[0]),
            message(&[(2, &DATA)], &[0]),
            message(&[(0, &DATA)], &[0]),
            message(&[(3, &DATA)], &[0]),
            message(&[(1, &DATA)], &[0, 0]),
            message(&[(1, &DATA)], &[1]),
            message(&[(1, &DATA)], &[]),
        ];

        for message in &bad {
            assert_eq!(only_call_data(message), None);
        }
    }
}
