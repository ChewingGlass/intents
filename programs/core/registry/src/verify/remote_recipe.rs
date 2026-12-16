//! A remote recipe: no builder can rebuild its instructions, so `begin_intent` checks what holds
//! for any instructions. Each built program is one that every `invokesOnly` of the implementation lists.
//! Each output that the implementation binds is the implementation's. Each account's role in the transaction is the
//! union of the roles that the planner states. The assertions then follow from the postconditions,
//! as for any recipe.

use anchor_lang::prelude::*;
use intents_engine::Recipe;

use crate::error::RegistryError;
use crate::verify::refused;
use crate::verify::span::SpanInstruction;

/// An output is one address of 32 bytes.
const OUTPUT_LEN: usize = 32;

/// Each output that the implementation binds must be the implementation's, and every output must be present.
pub fn check_outputs(recipe: &Recipe<'_>, outputs: &[u8]) -> Result<()> {
    let count = recipe.interface().outputs().map_err(|error| refused(error.into()))?.len();
    let (chunks, rest) = outputs.as_chunks::<OUTPUT_LEN>();
    require!(chunks.len() == count && rest.is_empty(), RegistryError::WrongOutputs);

    recipe.check_bound_outputs(outputs).map_err(refused)
}

/// Each instruction of the span calls a program that every `invokesOnly` of the implementation lists.
pub fn check_programs(recipe: &Recipe<'_>, span: &[SpanInstruction<'_>]) -> Result<()> {
    let implementation = recipe.implementation();
    let spec = |error: intents_spec::SpecError| refused(error.into());
    let addresses = implementation.implementation_addresses().map_err(spec)?;
    let lists = implementation
        .implementation_post_conditions()
        .map_err(spec)?
        .iter()
        .filter_map(|condition| condition.decode().map(|check| check.invokes_only()).transpose())
        .map(|programs| {
            let programs = programs.map_err(spec)?;
            let first = usize::from(programs.first());
            let end = first.checked_add(usize::from(programs.count())).ok_or(RegistryError::BadDocument)?;

            addresses.get(first..end).ok_or_else(|| RegistryError::BadDocument.into())
        })
        .collect::<Result<alloc::vec::Vec<_>>>()?;
    require!(!lists.is_empty(), RegistryError::ProgramNotListed);

    let listed = span.iter().all(|instruction| lists.iter().all(|list| list.contains(&instruction.program)));
    require!(listed, RegistryError::ProgramNotListed);

    Ok(())
}
