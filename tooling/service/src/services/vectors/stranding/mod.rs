//! Refuses a text after which a bunker could never move value out of its vault. The check derives
//! the scope that the text leaves from the own scope account and the text's intents, and it reads
//! which actions pay out from the registry's documents. Nothing that the request states about the
//! change decides it. A followed scope or another controller decides the future instead, so neither
//! strands.

mod catalog;
mod model;
mod reach;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use intents_client::json::base58;
use intents_spec::registry::labels::NOT_RECIPIENT_KINDS;
use intents_spec::Address;

use crate::requests::plan::{IntentRequest, PlanRequest};
use crate::resources::named_indexes;
use crate::{labels, ErrorCode, Service, ServiceError};

use super::scope_policy::scope_account;
use catalog::{actions_of, Action};
use model::{input_address, solana_org_name, texts, ScopeModel, UnknownChange};
use reach::{can_loosen, pays_out, runs_freely, LABELS_ADD};

/// Why a text strands the bunker.
#[derive(Debug, PartialEq, Eq)]
enum Stranding {
    NoPayout,
    NoLabeledAddresses,
    Unknown(String),
}

impl Stranding {
    fn refusal(self) -> ServiceError {
        let sentence = match self {
            Self::NoPayout => "After this text no action that the bunker's scope allows could move its funds out, and the bunker could never change its scope to allow one. The funds would stay in the vault for ever, so the service refuses the text.".to_owned(),
            Self::NoLabeledAddresses => "After this text every send of the bunker must go to a labeled address, the bunker has no labeled addresses, and it could never label one or change its scope. The funds would stay in the vault for ever, so the service refuses the text.".to_owned(),
            Self::Unknown(interface) => format!("The service does not know what {interface} does to the bunker's scope, so it refuses the text."),
        };

        ServiceError::refused(ErrorCode::StrandsBunker, sentence)
    }
}

/// Whether `intent` changes the scope at `scope` or its guard, or removes a label of `system`.
fn changes_own(intent: &IntentRequest, scope: &Address, system: &Address) -> bool {
    let name = solana_org_name(&intent.interface).unwrap_or_default();
    let names_scope = input_address(&intent.inputs, "scope").as_ref() == Some(scope);
    let removes_label = name == "labels.remove" && input_address(&intent.inputs, "owner").as_ref() == Some(system);

    (names_scope && (name.starts_with("scope.") || name.starts_with("guard."))) || removes_label
}

/// The labeled recipients of `system` that the text's label changes leave. The system wallet, its
/// own scope at `scope` and each entry of a kind in [`NOT_RECIPIENT_KINDS`] hold no funds that can
/// come back, so none counts. `book` maps each address of the book to the kind of its label.
fn recipients_after(
    book: HashMap<String, String>,
    intents: &[IntentRequest],
    system: &Address,
    scope: &Address,
) -> usize {
    let not_recipients = [base58(system), base58(scope)];
    let changes = intents.iter().filter(|intent| input_address(&intent.inputs, "owner").as_ref() == Some(system));
    let labeled = changes.fold(book, |mut held, intent| {
        let addresses = texts(&intent.inputs, "addresses");
        match solana_org_name(&intent.interface) {
            Some("labels.add") => held.extend(added_kinds(&addresses, &texts(&intent.inputs, "kinds"))),
            Some("labels.remove") => held.retain(|address, _| !addresses.contains(address)),
            Some(_) | None => (),
        }

        held
    });

    let recipient = |address: &String, kind: &String| {
        !not_recipients.contains(address) && !NOT_RECIPIENT_KINDS.contains(&kind.as_str())
    };

    labeled.iter().filter(|(address, kind)| recipient(address, kind)).count()
}

/// Each added address with the kind at its place, or `wallet`, the default of `labels.add`.
fn added_kinds(addresses: &[String], kinds: &[String]) -> Vec<(String, String)> {
    let kind = |at: usize| kinds.get(at).cloned().unwrap_or_else(|| "wallet".to_owned());

    addresses.iter().enumerate().map(|(at, address)| (address.clone(), kind(at))).collect()
}

/// Refuses `plan` when it strands the bunker whose own scope is `scope` and whose vault is `system`.
pub(super) async fn refuse_stranding(
    service: &Service,
    plan: &PlanRequest,
    scope: Address,
    system: Address,
) -> Result<(), ServiceError> {
    if !plan.intents.iter().any(|intent| changes_own(intent, &scope, &system)) {
        return Ok(());
    }

    let account = scope_account(service, &scope).await?;
    let before = ScopeModel::read(&account.data).map_err(|error| super::refused(error.to_string()))?;
    let after = before
        .apply(&plan.intents, &scope)
        .map_err(|UnknownChange(interface)| Stranding::Unknown(interface).refusal())?;
    if after.follows.is_some() || after.authority != system {
        return Ok(());
    }

    let actions = actions_of(&named_indexes(&service.chain, &service.registry).await?);
    if can_loosen(&after, &actions) {
        return Ok(());
    }

    let book = labels::book(service, &system).await?;
    let held = book.entries().iter().map(|entry| (entry.address().to_owned(), entry.kind().to_owned())).collect();
    match stranding_of(&after, &actions, recipients_after(held, &plan.intents, &system, &scope), &system) {
        Some(stranding) => Err(stranding.refusal()),
        None => Ok(()),
    }
}

/// The stranding definition, for the own scope `after` that a text leaves and the `labeled` recipients
/// that the bunker's book then holds: no action that the scope permits pays out of the vault, and the
/// bunker can no longer loosen its list.
fn stranding_of(after: &ScopeModel, actions: &[Action], labeled: usize, system: &Address) -> Option<Stranding> {
    if after.follows.is_some() || after.authority != *system || can_loosen(after, actions) {
        return None;
    }

    let labels_usable = labeled > 0 || runs_freely(after, actions, LABELS_ADD);
    match (pays_out(after, actions, labels_usable), pays_out(after, actions, true)) {
        (true, _) => None,
        (false, true) => Some(Stranding::NoLabeledAddresses),
        (false, false) => Some(Stranding::NoPayout),
    }
}
