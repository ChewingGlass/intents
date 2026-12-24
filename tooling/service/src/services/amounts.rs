//! Decimal token amounts in a request, rewritten in base units before the request compiles. The
//! planner's `BaseUnits` drives the rewrite, and the service answers each fetch from the chain. Those
//! reads are live, so the plan reads the same accounts from the cache.

use intents_chain::{CachedRpc, Freshness};
use intents_compiler::Catalog;
use intents_planner::{AccountMap, BaseUnitError, BaseUnitStep, BaseUnits, Payers};
use serde_json::Value;

use crate::{ErrorCode, ServiceError};

/// `request` with each `{ "decimal": … }` amount in the base units of its mint. `payers` are the
/// payers of a request that holds one intent. A plan request states its own.
pub async fn in_base_units(
    chain: &CachedRpc,
    catalog: &Catalog,
    request: &Value,
    payers: Option<Payers<'_>>,
) -> Result<Value, ServiceError> {
    let mut rewrite = BaseUnits::new(catalog, request, payers);
    let mut accounts = AccountMap::default();

    loop {
        match rewrite.next(&accounts).map_err(refusal)? {
            BaseUnitStep::Done(rewritten) => return Ok(rewritten),
            BaseUnitStep::Fetch(addresses) => {
                let fetched = chain.accounts(&addresses, Freshness::Live).await?;
                accounts.insert_fetched(&addresses, fetched);
            }
        }
    }
}

fn refusal(error: BaseUnitError) -> ServiceError {
    let message = error.render("request");

    match error {
        BaseUnitError::Findings { report, source } => ServiceError::compile(&report, &source),
        BaseUnitError::Plan(error) => error.into(),
        BaseUnitError::NotAMint(_) => ServiceError::refused(ErrorCode::NotAMint, message),
        BaseUnitError::NoPayers => ServiceError::refused(ErrorCode::NoPayers, message),
        BaseUnitError::MissingIntent => ServiceError::refused(ErrorCode::InvalidIntent, message),
        BaseUnitError::Unresolved { .. } => ServiceError::refused(ErrorCode::Unresolved, message),
    }
}
