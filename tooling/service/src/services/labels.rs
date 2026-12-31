//! The entries of a labels list (`DESIGN.md`, 4.5). An organization's list suggests values for an
//! interface's inputs, and no message prints it. A user's book holds the only labels that the
//! user's messages print.

use crate::ErrorCode;
use serde::Serialize;

use intents_chain::Freshness;
use intents_client::json::base58;
use intents_planner::Name;
use intents_registry_client::{labels_address, organization_address};
use intents_spec::registry::labels::Labels;
use intents_spec::{Address, REGISTRY_PROGRAM};

use crate::error::ServiceError;
use crate::Service;

/// `GET /v1/labels/{organization}/{name}`: an organization's list, such as `solana.org/assets`.
pub async fn list(service: &Service, organization: &str, name: &str) -> Result<LabelList, ServiceError> {
    let owner = organization_address(organization).map_err(refused)?;
    let address = labels_address(&owner, name).map_err(refused)?;

    entries(service, &address).await
}

/// A labels list: an organization's list, or a user's book. A list that does not exist yet has no
/// entries.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct LabelList {
    address: String,
    entries: Vec<LabelEntry>,
}

impl LabelList {
    pub(crate) fn entries(&self) -> &[LabelEntry] {
        &self.entries
    }
}

/// The label that names an address, and the kind of the address.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct LabelEntry {
    address: String,
    label: String,
    kind: String,
}

impl LabelEntry {
    /// The address, in Base58.
    pub(crate) fn address(&self) -> &str {
        &self.address
    }

    pub(crate) fn kind(&self) -> &str {
        &self.kind
    }
}

/// `GET /v1/labels/book/{owner}`: the book of a user, or of a wallet's vault.
pub async fn book(service: &Service, owner: &Address) -> Result<LabelList, ServiceError> {
    entries(service, &labels_address(owner, "").map_err(refused)?).await
}

/// The list's entries, or none when the registry holds no list there yet.
async fn entries(service: &Service, address: &Address) -> Result<LabelList, ServiceError> {
    let account = service.chain.account(address, Freshness::Live).await?;
    let Some(account) = account else { return Ok(LabelList { address: base58(address), entries: Vec::new() }) };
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

            Ok(LabelEntry { address: base58(&entry.address), label: label.to_owned(), kind: kind.to_owned() })
        })
        .collect::<Result<Vec<_>, ServiceError>>()?;

    Ok(LabelList { address: base58(address), entries })
}

/// The labels of organization lists, such as `solana.org/assets`, for a display that people read.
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

            Some(Name { address: entry.address, label })
        })
        .collect()
}

fn refused(error: impl ToString) -> ServiceError {
    ServiceError::refused(ErrorCode::Labels, error.to_string())
}
