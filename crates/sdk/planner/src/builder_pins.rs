use intents_engine::{Chain, Recipe};
use intents_registry_client::{builder_program_data_address, IndexView, REGISTRY_PROGRAM};
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, RecipeKind};

use crate::registry::index_address;
use crate::PlanError;

pub(crate) enum PinAccounts {
    Fetch(Vec<Address>),
    Ready(Vec<Address>),
}

/// The program data account of the recipe's builder, when its implementation pins one.
pub(crate) fn for_segment<C: Chain>(
    recipe: &Recipe<'_>,
    chain: &C,
    delivery: crate::Delivery,
) -> Result<PinAccounts, PlanError> {
    let implementation = recipe.implementation();
    let checked = delivery == crate::Delivery::Registry && implementation.recipe()? == RecipeKind::Program;

    if !checked {
        return Ok(PinAccounts::Ready(Vec::new()));
    }

    let id = implementation.id();
    let address = index_address(DocumentKind::Implementation, id)?;
    let Some(account) = chain.account(&address) else { return Ok(PinAccounts::Fetch(vec![address])) };

    if *account.owner != REGISTRY_PROGRAM {
        return Ok(PinAccounts::Ready(Vec::new()));
    }

    let index = IndexView::parse(account.data).map_err(|_| PlanError::Unresolved)?;
    let pinned = index.builder_pin(&id.version).map(|pin| builder_program_data_address(&pin.program));

    Ok(PinAccounts::Ready(pinned.transpose().map_err(|_| PlanError::NoRegistryAddress)?.into_iter().collect()))
}
