//! A static recipe: the engine builds the instructions and binds the outputs.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{BuiltInstruction, Chain, EngineError, Recipe, TableAccount};

use crate::verify::registry::ResolvedRecipe;
use crate::verify::span::{SpanAccount, SpanInstruction};
use crate::verify::{collect_sized, collect_with_capacity, refused};

/// Whether `stated` holds the output addresses that the implementation binds, in borsh. Every
/// address resolves before the result, so a refused address fails first.
pub fn outputs_match(recipe: &Recipe<'_>, stated: &[u8]) -> Result<bool> {
    let count = recipe.interface().outputs().map_err(refused)?.len();
    let (chunks, rest) = stated.as_chunks::<32>();
    let mut chunks = chunks.iter();

    let mut addresses = (0u8..).take(count).map(intents_spec::Index::new).map(|output| recipe.output_address(output));
    let each_matches = addresses.try_fold(true, |matches, address| {
        Ok::<_, anchor_lang::Error>(matches & (chunks.next() == Some(&address.map_err(refused)?.0)))
    })?;

    Ok(each_matches && chunks.next().is_none() && rest.is_empty())
}

/// The implementation's instructions, each account with its built role.
pub fn build<C: Chain>(resolved: &ResolvedRecipe<'_>, chain: &C) -> Result<Vec<SpanInstruction<'static>>> {
    let recipe = resolved.recipe();
    let account = |account: core::result::Result<TableAccount, EngineError>| -> Result<SpanAccount> {
        let account = account.map_err(refused)?;

        Ok(SpanAccount { key: resolved.account(account.index)?, role: account.role })
    };
    let instruction = |built: core::result::Result<BuiltInstruction<'_, C>, EngineError>| {
        let built = built.map_err(refused)?;
        let data = data(&built)?;
        let accounts = collect_sized(built.table_accounts().map_err(refused)?.map(account))?;

        Ok(SpanInstruction { program: resolved.account(built.program_index)?, accounts, data: Cow::Owned(data) })
    };

    let count = recipe.implementation().instructions().map_err(refused)?.len();

    collect_with_capacity(count, recipe.instructions(chain).map_err(refused)?.map(instruction))
}

/// The data of most instructions fits, so it is allocated once. Its exact length would cost a
/// second pass over the segments.
const USUAL_DATA_LEN: usize = 64;

/// The bytes of the instruction's data segments, one after another.
pub fn data<C: Chain>(built: &BuiltInstruction<'_, C>) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(USUAL_DATA_LEN);
    built
        .data()
        .try_for_each(|segment| segment.map(|segment| data.extend_from_slice(segment.as_slice())))
        .map_err(refused)?;

    Ok(data)
}
