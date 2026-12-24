//! The entries of a labels list (`DESIGN.md`, 4.5). An organization's list suggests values for an
//! interface's inputs, and no message prints it. A user's book holds the only labels that the
//! user's messages print.

use crate::ErrorCode;
use serde_json::{json, Value};

use intents_chain::Freshness;
use intents_client::json::{base58, from_base58};
use intents_planner::{Name, NameSource};
use intents_registry_client::{labels_address, organization_address};
use intents_spec::registry::labels::Labels;
use intents_spec::{Address, REGISTRY_PROGRAM};

use crate::error::ServiceError;
use crate::Service;

/// `GET /v1/labels/{organization}/{name}`: an organization's list, such as `chewing.glass/assets`.
pub async fn list(service: &Service, organization: &str, name: &str) -> Result<Value, ServiceError> {
    let owner = organization_address(organization).map_err(refused)?;
    let address = labels_address(&owner, name).map_err(refused)?;

    entries(service, &address).await
}

/// `GET /v1/labels/book/{owner}`: the book of a user, or of a wallet's vault.
pub async fn book(service: &Service, owner: &str) -> Result<Value, ServiceError> {
    let owner = from_base58(owner).ok_or_else(|| ServiceError::invalid_request("the owner is a base58 address"))?;

    entries(service, &labels_address(&owner, "").map_err(refused)?).await
}

/// The list's entries, or none when the registry holds no list there yet.
async fn entries(service: &Service, address: &Address) -> Result<Value, ServiceError> {
    let account = service.chain.accounts(&[*address], Freshness::Live).await?.into_iter().next().flatten();
    let Some(account) = account else { return Ok(json!({ "address": base58(address), "entries": [] })) };
    if account.owner != REGISTRY_PROGRAM {
        return Err(refused("a labels list must belong to the registry"));
    }

    let labels = Labels::parse(&account.data).map_err(|error| refused(format!("not a labels list: {error}")))?;

    let entries = labels
        .entries
        .iter()
        .map(|entry| {
            let label = entry.label().map_err(|error| refused(error.to_string()))?;
            let kind = labels.kind(entry).map_err(|error| refused(error.to_string()))?;

            Ok(json!({ "address": base58(&entry.address), "label": label, "kind": kind }))
        })
        .collect::<Result<Vec<_>, ServiceError>>()?;

    Ok(json!({ "address": base58(address), "entries": entries }))
}

/// The labels of organization lists, such as `chewing.glass/assets`, for a display that people read.
/// No message prints them (`DESIGN.md`, 4.5). A list that the registry does not hold names nothing.
/// The lists cost one `getMultipleAccounts`.
pub async fn display_names(service: &Service, lists: &[String]) -> Result<Vec<Name>, ServiceError> {
    if lists.is_empty() {
        return Ok(Vec::new());
    }

    let addresses = lists
        .iter()
        .map(|list| {
            let (organization, name) = list
                .split_once('/')
                .ok_or_else(|| ServiceError::invalid_request("a list is `<organization>/<name>`"))?;

            labels_address(&organization_address(organization).map_err(refused)?, name).map_err(refused)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let accounts = service.chain.accounts(&addresses, Freshness::Live).await?;

    Ok(accounts
        .into_iter()
        .flatten()
        .filter(|account| account.owner == REGISTRY_PROGRAM)
        .filter_map(|account| Labels::parse(&account.data).ok().map(|labels| labels_names(&labels)))
        .flatten()
        .collect())
}

fn labels_names(labels: &Labels<'_>) -> Vec<Name> {
    labels
        .entries
        .iter()
        .filter_map(|entry| {
            let label = entry.label().ok()?.to_owned();

            Some(Name { address: entry.address, label, source: NameSource::OrganizationList })
        })
        .collect()
}

fn refused(error: impl ToString) -> ServiceError {
    ServiceError::refused(ErrorCode::Labels, error.to_string())
}
