use sdp_intents_engine::Recipe;
use sdp_intents_spec::{Address, BaseType, SpecError};

use crate::PlanError;

/// The addresses that the inputs of the interface and of the implementation hold.
pub(crate) fn input_accounts(recipe: &Recipe<'_>) -> Result<Vec<Address>, PlanError> {
    let schema = recipe.schema();
    let addresses = schema
        .references()?
        .map(|reference| {
            let field = schema.field(reference)?;
            let input = field.declaration;
            let value_type = input.value_type()?;
            if !matches!(value_type.base, BaseType::Address | BaseType::Mint) {
                return Ok(Vec::new());
            }

            let bytes = recipe.intent().input(field.position)?;
            let bytes = match (input.optional(), bytes) {
                (true, [0]) => return Ok(Vec::new()),
                (true, [1, bytes @ ..]) => bytes,
                (true, _) => return Err(SpecError::LengthMismatch),
                (false, bytes) => bytes,
            };
            let bytes = if value_type.array { bytes.get(4..).ok_or(SpecError::Truncated)? } else { bytes };
            let (keys, _) = bytes.as_chunks::<32>();

            Ok(keys.iter().copied().map(Address).collect())
        })
        .collect::<Result<Vec<_>, SpecError>>()?;

    Ok(addresses.into_iter().flatten().collect())
}
