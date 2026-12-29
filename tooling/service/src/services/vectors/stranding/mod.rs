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

use std::collections::HashSet;

use intents_client::json::base58;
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
    NoContacts,
    Unknown(String),
}

impl Stranding {
    fn refusal(self) -> ServiceError {
        let sentence = match self {
            Self::NoPayout => "After this text no action that the bunker's scope allows could move its funds out, and the bunker could never change its scope to allow one. The funds would stay in the vault for ever, so the service refuses the text.".to_owned(),
            Self::NoContacts => "After this text every send of the bunker must go to a contact, the bunker has no contacts, and it could never add one or change its scope. The funds would stay in the vault for ever, so the service refuses the text.".to_owned(),
            Self::Unknown(interface) => format!("The service does not know what {interface} does to the bunker's scope, so it refuses the text."),
        };

        ServiceError::refused(ErrorCode::StrandsBunker, sentence)
    }
}

/// Whether `intent` changes the scope at `scope` or its guard, or removes a contact of `system`.
fn changes_own(intent: &IntentRequest, scope: &Address, system: &Address) -> bool {
    let name = solana_org_name(&intent.interface).unwrap_or_default();
    let names_scope = input_address(&intent.inputs, "scope").as_ref() == Some(scope);
    let removes_contact = name == "labels.remove" && input_address(&intent.inputs, "owner").as_ref() == Some(system);

    (names_scope && (name.starts_with("scope.") || name.starts_with("guard."))) || removes_contact
}

/// The contacts of `system` that the text's label changes leave, without the system wallet itself.
fn contacts_after(book: Vec<String>, intents: &[IntentRequest], system: &Address) -> usize {
    let own = base58(system);
    let changes = intents.iter().filter(|intent| input_address(&intent.inputs, "owner").as_ref() == Some(system));
    let contacts = changes.fold(book.into_iter().collect::<HashSet<String>>(), |mut held, intent| {
        let addresses = texts(&intent.inputs, "addresses");
        match solana_org_name(&intent.interface) {
            Some("labels.add") => held.extend(addresses),
            Some("labels.remove") => held.retain(|address| !addresses.contains(address)),
            Some(_) | None => (),
        }

        held
    });

    contacts.iter().filter(|address| **address != own).count()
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

    let book = labels::book(service, &system).await?.addresses().map(str::to_owned).collect();
    match stranding_of(&after, &actions, contacts_after(book, &plan.intents, &system), &system) {
        Some(stranding) => Err(stranding.refusal()),
        None => Ok(()),
    }
}

/// The stranding definition, for the own scope `after` that a text leaves and the `contacts` that
/// the bunker's book then holds: no action that the scope permits pays out of the vault, and the
/// bunker can no longer loosen its list.
fn stranding_of(after: &ScopeModel, actions: &[Action], contacts: usize, system: &Address) -> Option<Stranding> {
    if after.follows.is_some() || after.authority != *system || can_loosen(after, actions) {
        return None;
    }

    let contacts_usable = contacts > 0 || runs_freely(after, actions, LABELS_ADD);
    match (pays_out(after, actions, contacts_usable), pays_out(after, actions, true)) {
        (true, _) => None,
        (false, true) => Some(Stranding::NoContacts),
        (false, false) => Some(Stranding::NoPayout),
    }
}
