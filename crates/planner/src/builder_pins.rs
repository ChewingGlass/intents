use sdp_intents_engine::{Chain, Recipe};
use sdp_intents_registry_client::{builder_program_data_address, IndexView, REGISTRY_PROGRAM};
use sdp_intents_spec::wire::{DocumentIdV1, DocumentKind};
use sdp_intents_spec::{Address, Implementation, Intent, RecipeKind};

use crate::registry::{index_address, read_version, version_address};
use crate::witness::PlannedWitness;
use crate::PlanError;

pub(crate) enum PinAccounts {
    Fetch(Vec<Address>),
    Ready(Vec<Address>),
}

pub(crate) fn for_segment<C: Chain>(
    recipe: &Recipe<'_>,
    stated_steps: &[Vec<u8>],
    witnesses: &[PlannedWitness],
    chain: &C,
) -> Result<PinAccounts, PlanError> {
    if !recipe.intent().options()?.verify_intent {
        return Ok(PinAccounts::Ready(Vec::new()));
    }

    let own = program_implementation(*recipe.implementation())?;
    let stated = recipe.stated_intent()?.map(|stated| stated.document);
    let stated = stated
        .into_iter()
        .chain(stated_steps.iter().map(Vec::as_slice))
        .map(|intent| {
            let intent = Intent::parse(intent)?;
            let version = version_address(DocumentKind::Implementation, intent.implementation())?;
            let implementation = Implementation::parse_published(read_version(chain, &version)?)?;

            program_implementation(implementation)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let ids = own
        .into_iter()
        .chain(stated.into_iter().flatten())
        .chain(witnesses.iter().flat_map(|witness| witness.program_implementations.iter().copied()));

    pins(ids, chain)
}

pub(crate) fn program_implementation(implementation: Implementation<'_>) -> Result<Option<DocumentIdV1>, PlanError> {
    Ok((implementation.recipe()? == RecipeKind::Program).then_some(*implementation.id()))
}

fn pins<C: Chain>(ids: impl Iterator<Item = DocumentIdV1>, chain: &C) -> Result<PinAccounts, PlanError> {
    let mut missing = Vec::new();
    let mut program_data = Vec::new();

    for id in ids {
        let address = index_address(DocumentKind::Implementation, &id)?;
        let Some(account) = chain.account(&address) else {
            if !missing.contains(&address) {
                missing.push(address);
            }

            continue;
        };

        if *account.owner != REGISTRY_PROGRAM {
            continue;
        }

        let index = IndexView::parse(account.data).map_err(|_| PlanError::Unresolved)?;

        if let Some(pin) = index.builder_pin(&id.version) {
            let address = builder_program_data_address(&pin.program).map_err(|_| PlanError::NoRegistryAddress)?;

            if !program_data.contains(&address) {
                program_data.push(address);
            }
        }
    }

    match missing.is_empty() {
        true => Ok(PinAccounts::Ready(program_data)),
        false => Ok(PinAccounts::Fetch(missing)),
    }
}
