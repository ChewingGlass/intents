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
use intents_spec::registry::labels::BookLimit;
use intents_spec::Address;

use crate::requests::plan::{IntentRequest, PlanRequest};
use crate::resources::named_indexes;
use crate::{labels, ErrorCode, Service, ServiceError};

use super::scope_policy::scope_account;
use catalog::{actions_of, Action};
use model::{input_address, solana_org_name, texts, ScopeModel, UnknownChange};
use reach::{can_loosen, pays_out, runs_freely, LimitedInput, LABELS_ADD};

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

/// Whether `intent` changes the scope at `scope` or its guard, or changes the book of `system`. An
/// add can give an entry another kind, which takes it out of the recipients of a limit on its old kind.
fn changes_own(intent: &IntentRequest, scope: &Address, system: &Address) -> bool {
    let name = solana_org_name(&intent.interface).unwrap_or_default();
    let names_scope = input_address(&intent.inputs, "scope").as_ref() == Some(scope);
    let edits_book = matches!(name, "labels.add" | "labels.remove")
        && input_address(&intent.inputs, "owner").as_ref() == Some(system);

    (names_scope && (name.starts_with("scope.") || name.starts_with("guard."))) || edits_book
}

/// The kinds of accounts of programs. Funds that a send moves there cannot come back, so no entry of
/// these kinds counts as a recipient.
const PROGRAM_KINDS: [&str; 2] = ["multisig", "scope"];

/// The book of `system` that the text's label changes leave, which maps each address to the kind of
/// its label. An add of a held address replaces its kind.
fn book_after(book: HashMap<String, String>, intents: &[IntentRequest], system: &Address) -> HashMap<String, String> {
    let changes = intents.iter().filter(|intent| input_address(&intent.inputs, "owner").as_ref() == Some(system));

    changes.fold(book, |mut held, intent| {
        let addresses = texts(&intent.inputs, "addresses");
        match solana_org_name(&intent.interface) {
            Some("labels.add") => held.extend(added_kinds(&addresses, &texts(&intent.inputs, "kinds"))),
            Some("labels.remove") => held.retain(|address, _| !addresses.contains(address)),
            Some(_) | None => (),
        }

        held
    })
}

/// The bunker's book after a text, which an `in label book` limit reads.
struct Recipients<'a> {
    book: &'a HashMap<String, String>,
    system: String,
    scope: String,
}

impl Recipients<'_> {
    /// How many entries a send under the `in label book` value `kind` can pay ([`BookLimit`]). The
    /// system wallet, its own scope and an account of a program hold no funds that can come back,
    /// so none counts, also under a limit that names a kind of program account.
    fn count(&self, kind: &[u8; 32]) -> usize {
        let admits = |held: &str| match BookLimit::parse(kind) {
            Ok(BookLimit(named)) => held == named && !PROGRAM_KINDS.contains(&named),
            Err(_) => false,
        };
        let recipient =
            |address: &String, held: &String| *address != self.system && *address != self.scope && admits(held);

        self.book.iter().filter(|(address, held)| recipient(address, held)).count()
    }

    /// Whether the book holds `address` with the kind that `kind` names, for an input that an `==`
    /// limit fixes. A recipient must also be able to receive funds, as [`Self::count`] says.
    fn holds_address(&self, address: &[u8; 32], kind: &[u8; 32], recipient: bool) -> bool {
        let text = base58(&Address(*address));
        let admits = |held: &str| match recipient {
            true => text != self.system && text != self.scope && !PROGRAM_KINDS.contains(&held),
            false => true,
        };

        BookLimit::parse(kind)
            .is_ok_and(|BookLimit(named)| self.book.get(&text).is_some_and(|held| held == named && admits(held)))
    }

    /// Whether the book holds an entry of the kind that `kind` names, for a limit on an input that
    /// is not the recipient, such as the multisig of a vote.
    fn holds(&self, kind: &[u8; 32]) -> bool {
        BookLimit::parse(kind).is_ok_and(|BookLimit(named)| self.book.values().any(|held| held == named))
    }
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
    let book = book_after(held, &plan.intents, &system);
    let recipients = Recipients { book: &book, system: base58(&system), scope: base58(&scope) };
    match stranding_of(&after, &actions, &recipients, &system) {
        Some(stranding) => Err(stranding.refusal()),
        None => Ok(()),
    }
}

/// The stranding definition, for the own scope `after` that a text leaves and the `recipients` that
/// the bunker's book then holds: no action that the scope permits pays out of the vault, and the
/// bunker can no longer loosen its list.
fn stranding_of(
    after: &ScopeModel,
    actions: &[Action],
    recipients: &Recipients<'_>,
    system: &Address,
) -> Option<Stranding> {
    if after.follows.is_some() || after.authority != *system || can_loosen(after, actions) {
        return None;
    }

    let adds_labels = runs_freely(after, actions, LABELS_ADD);
    let labels_usable = |kind: &[u8; 32], input: LimitedInput, fixed: Option<&[u8; 32]>| {
        let recipient = input == LimitedInput::Recipient;
        let held = match (input, fixed) {
            (LimitedInput::Sender, _) => recipients.holds_address(&system.0, kind, false),
            (LimitedInput::Recipient | LimitedInput::Other, Some(address)) => {
                recipients.holds_address(address, kind, recipient)
            }
            (LimitedInput::Recipient, None) => recipients.count(kind) > 0,
            (LimitedInput::Other, None) => recipients.holds(kind),
        };

        held || adds_labels
    };
    match (pays_out(after, actions, &labels_usable), pays_out(after, actions, &|_, _, _| true)) {
        (true, _) => None,
        (false, true) => Some(Stranding::NoLabeledAddresses),
        (false, false) => Some(Stranding::NoPayout),
    }
}
