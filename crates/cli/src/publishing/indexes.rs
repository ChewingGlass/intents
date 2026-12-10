use sdp_intents_client::json::base58;
use sdp_intents_compiler::Id;
use sdp_intents_registry_client::{Deprecation, IndexChange, IndexView};

use sdp_intents_spec::Address;

use crate::lint::publisher;
use crate::settings::IndexSettings;
use crate::tree::Kind;

use serde_json::Value;

use super::{document_kind, index_of, intent_step, RegistryIntent, Step, Sync};
impl Sync<'_> {
    /// The head, then the authorities, that the index file states.
    pub(super) fn index_tail(&self, kind: Kind, id: &Id) -> Result<Vec<Step>, String> {
        let Some(settings) = self.index_settings(kind, id) else { return Ok(Vec::new()) };
        let index = index_of(document_kind(kind), id)?;
        let view = self.index(&index)?;
        let change = self.change(id, index);

        let current_head = view.as_ref().and_then(IndexView::head);
        let head = settings.head.filter(|head| current_head != Some(*head)).map(|head| {
            let document = format!("{id}@{head}");
            let intent = RegistryIntent::by_authority("registry.setHead", &[("document", Value::from(document))]);

            intent_step(format!("set the head of {id} to {head}"), vec![change.set_head(&head)], intent)
        });

        let update = view.as_ref().map_or(Address::default(), |view| *view.update_authority());
        let update_step = (update != settings.update_authority).then(|| {
            let description = format!("move the update authority of {id} to {}", base58(&settings.update_authority));
            let intent = authority_move(&id.to_string(), "update", &settings.update_authority);

            intent_step(description, vec![change.set_update_authority(&settings.update_authority)], intent)
        });

        let approve = view.as_ref().map_or(Address::default(), |view| *view.approve_authority());
        let approve_step = (kind == Kind::Interface && approve != settings.approve_authority).then(|| {
            let description = format!("move the approve authority of {id} to {}", base58(&settings.approve_authority));
            let intent = authority_move(&id.to_string(), "approve", &settings.approve_authority);

            intent_step(description, vec![change.set_approve_authority(&settings.approve_authority)], intent)
        });

        Ok(head.into_iter().chain(update_step).chain(approve_step).collect())
    }

    /// The deprecation that the index file states, when the index holds another. Every
    /// replacement exists by now, and no authority has moved yet.
    pub(super) fn deprecation_step(&self, kind: Kind, id: &Id) -> Result<Option<Step>, String> {
        let Some(settings) = self.index_settings(kind, id) else { return Ok(None) };
        let index = index_of(document_kind(kind), id)?;
        let view = self.index(&index)?;
        let change = self.change(id, index);

        let deprecation = settings
            .deprecated
            .as_ref()
            .map(|deprecated| {
                let replaced_by = deprecated
                    .replaced_by
                    .as_ref()
                    .map(|replacement| index_of(document_kind(kind), replacement))
                    .transpose()?;

                Ok::<_, String>(Deprecation { replaced_by, end_of_life: deprecated.end_of_life })
            })
            .transpose()?;

        Ok((view.as_ref().and_then(IndexView::deprecation) != deprecation).then(|| {
            let instructions = vec![change.set_deprecation(deprecation.as_ref())];
            let document = ("document", Value::from(id.to_string()));

            match settings.deprecated.as_ref() {
                Some(deprecated) => {
                    let replacement =
                        deprecated.replaced_by.as_ref().map_or(Value::Null, |id| Value::from(id.to_string()));
                    let end_of_life = deprecated.end_of_life.map_or(Value::Null, |time| Value::from(time.to_string()));
                    let inputs = [document, ("replacement", replacement), ("endOfLife", end_of_life)];
                    let intent = RegistryIntent::by_authority("registry.deprecate", &inputs);

                    intent_step(format!("deprecate {id}"), instructions, intent)
                }
                None => {
                    let intent = RegistryIntent::by_authority("registry.undeprecate", &[document]);

                    intent_step(format!("clear the deprecation of {id}"), instructions, intent)
                }
            }
        }))
    }

    pub(super) fn change(&self, id: &Id, index: Address) -> IndexChange {
        IndexChange { authority: self.authority, organization: publisher(&id.organization), index }
    }

    pub(super) fn index_settings(&self, kind: Kind, id: &Id) -> Option<&IndexSettings> {
        self.indexes.iter().find(|settings| settings.kind == kind && settings.id == *id)
    }

    /// The index at `address`, or `None` when the registry holds no index there.
    pub(super) fn index(&self, address: &Address) -> Result<Option<IndexView<'_>>, String> {
        self.accounts
            .get(address)
            .map(|account| IndexView::parse(&account.data).map_err(|error| error.to_string()))
            .transpose()
    }

    pub(super) fn exists(&self, address: &Address) -> bool {
        self.accounts.contains_key(address)
    }
}

/// `registry.setAuthority` of `role` on `document`. A default address follows the organization
/// authority, which the interface states by leaving `newAuthority` out.
pub(super) fn authority_move(document: &str, role: &str, new_authority: &Address) -> RegistryIntent {
    let new_authority = match *new_authority == Address::default() {
        true => Value::Null,
        false => Value::from(base58(new_authority)),
    };
    let inputs = [("document", Value::from(document)), ("role", Value::from(role)), ("newAuthority", new_authority)];

    RegistryIntent::by_authority("registry.setAuthority", &inputs)
}
