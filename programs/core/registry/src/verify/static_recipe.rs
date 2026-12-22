//! A static recipe: the engine builds the instructions and binds the outputs.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{Chain, Recipe};
use intents_guards::Meta;

use crate::verify::refused;
use crate::verify::span::SpanInstruction;

/// The output addresses that the implementation binds, in borsh.
pub fn outputs(recipe: &Recipe<'_>) -> Result<Vec<u8>> {
    let count = recipe.interface().outputs().map_err(|error| refused(error.into()))?.len();

    (0u8..)
        .take(count)
        .map(intents_spec::Index::new)
        .map(|output| recipe.output_address(output).map(|address| address.0).map_err(refused))
        .collect::<Result<Vec<_>>>()
        .map(|addresses| addresses.concat())
}

/// The implementation's instructions, each account with its built role.
pub fn build<C: Chain>(recipe: &Recipe<'_>, chain: &C) -> Result<Vec<SpanInstruction<'static>>> {
    recipe
        .instructions(chain)
        .map_err(refused)?
        .map(|built| {
            let built = built.map_err(refused)?;
            let account = |account: core::result::Result<_, _>| -> Result<Meta> {
                let account: intents_engine::BuiltAccount<'_> = account.map_err(refused)?;

                Ok(Meta { address: *account.address, role: account.role })
            };
            let data = built.data().try_fold(Vec::new(), |mut data, segment| {
                data.extend_from_slice(segment.map_err(refused)?.as_slice());

                Ok::<Vec<u8>, anchor_lang::Error>(data)
            })?;

            Ok(SpanInstruction {
                program: *built.program,
                accounts: built.accounts().map(account).collect::<Result<_>>()?,
                data: Cow::Owned(data),
            })
        })
        .collect()
}
