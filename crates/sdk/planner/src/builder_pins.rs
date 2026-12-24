use intents_engine::{Chain, Recipe};
use intents_registry_client::{builder_program_data_address, IndexView, REGISTRY_PROGRAM};
use intents_spec::{Address, RecipeKind};

use crate::registry::fixed_accounts;
use crate::version_age::{check_step, StepIndexes, VersionAge};
use crate::PlanError;

pub(crate) enum PinAccounts {
    Fetch(Vec<Address>),
    Ready(Vec<Address>),
}

/// The program data account of the recipe's builder, when its implementation pins one or `age` sets
/// a minimum, once the step is old enough for `age`. The registry is exempt as a builder.
pub(crate) fn for_segment<C: Chain>(
    recipe: &Recipe<'_>,
    chain: &C,
    delivery: crate::Delivery,
    age: VersionAge,
) -> Result<PinAccounts, PlanError> {
    let implementation = recipe.implementation();
    let program = implementation.recipe()? == RecipeKind::Program;
    if delivery != crate::Delivery::Registry || (!program && age.is_none()) {
        return Ok(PinAccounts::Ready(Vec::new()));
    }

    let [interface, implementation_index, ..] = fixed_accounts(recipe)?;
    let builder =
        program.then(|| implementation.builder()).transpose()?.filter(|builder| **builder != REGISTRY_PROGRAM);
    let builder_data = builder.filter(|_| !age.is_none()).map(program_data).transpose()?;
    let indexes = StepIndexes { interface, implementation: implementation_index, builder_data };

    let read = [Some(implementation_index), (!age.is_none()).then_some(interface), builder_data];
    let missing: Vec<Address> = read.into_iter().flatten().filter(|address| chain.account(address).is_none()).collect();
    if !missing.is_empty() {
        return Ok(PinAccounts::Fetch(missing));
    }

    let Some(account) = chain.account(&implementation_index).filter(|account| *account.owner == REGISTRY_PROGRAM)
    else {
        return Ok(PinAccounts::Ready(Vec::new()));
    };

    if !age.is_none() {
        check_step(recipe, chain, &indexes, age)?;
    }

    let index = IndexView::parse(account.data).map_err(|_| PlanError::Unresolved)?;
    let pinned = index.builder_pin(&implementation.id().version).map(|pin| program_data(&pin.program)).transpose()?;

    Ok(PinAccounts::Ready(builder_data.or(pinned).into_iter().collect()))
}

fn program_data(program: &Address) -> Result<Address, PlanError> {
    builder_program_data_address(program).map_err(|_| PlanError::NoRegistryAddress)
}
