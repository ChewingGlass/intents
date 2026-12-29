//! The deprecation of each retired document that the registry holds (`crate::retired`). A retired
//! interface names its replacement once the registry holds it or the plan publishes it, so a later
//! plan adds a replacement that an earlier one could not name.

use intents_compiler::Id;
use intents_registry_client::Deprecation;
use intents_spec::wire::DocumentKind;
use intents_spec::Address;

use serde_json::Value;

use crate::error::CliError;
use crate::retired::RetiredDocument;

use super::{document_kind, index_of, intent_step, PublishPlan, RegistryIntent, Step};

impl PublishPlan<'_> {
    /// The index of each retired document and of each replacement, which the steps read.
    pub fn retired_addresses(retired: &[RetiredDocument]) -> Result<Vec<Address>, CliError> {
        let indexes = retired.iter().flat_map(|document| {
            let replacement = document.replaced_by.as_ref().map(|id| index_of(DocumentKind::Interface, id));

            [Some(index_of(document_kind(document.kind), &document.id)), replacement].into_iter().flatten()
        });

        indexes.collect()
    }

    /// The deprecation of each retired document of the published organizations, where the registry
    /// holds its index with another deprecation.
    pub(super) fn retirement_steps(&self) -> Result<Vec<Step>, CliError> {
        let ours = self.retired.iter().filter(|document| self.publishes_organization(&document.id.organization));
        let steps = ours.map(|document| self.retirement_step(document)).collect::<Result<Vec<_>, CliError>>()?;

        Ok(steps.into_iter().flatten().collect())
    }

    fn retirement_step(&self, document: &RetiredDocument) -> Result<Option<Step>, CliError> {
        let index = index_of(document_kind(document.kind), &document.id)?;
        let Some(view) = self.index(&index)? else { return Ok(None) };
        let replacement = match document.replaced_by.as_ref() {
            Some(id) if self.replacement_lands(id)? => Some(id),
            Some(_) | None => None,
        };
        let replaced_by = replacement.map(|id| index_of(DocumentKind::Interface, id)).transpose()?;
        let deprecation = Deprecation { replaced_by, end_of_life: None };

        if view.deprecation() == Some(deprecation) {
            return Ok(None);
        }

        let instruction = self.change(&document.id, index).set_deprecation(Some(&deprecation));
        let inputs = [
            ("document", Value::from(document.id.to_string())),
            ("replacement", replacement.map_or(Value::Null, |id| Value::from(id.to_string()))),
            ("endOfLife", Value::Null),
        ];
        let intent = RegistryIntent::by_authority("registry.deprecate", &inputs);
        let description = match replacement {
            Some(id) => format!("deprecate the retired {}, replaced by {id}", document.id),
            None => format!("deprecate the retired {}", document.id),
        };

        Ok(Some(intent_step(description, vec![instruction], intent)))
    }

    /// The registry refuses a replacement index that does not exist when the deprecation runs.
    fn replacement_lands(&self, id: &Id) -> Result<bool, CliError> {
        let published = self.publishes_organization(&id.organization)
            && self.catalog.interfaces().any(|interface| interface.id == *id);

        Ok(published || self.exists(&index_of(DocumentKind::Interface, id)?))
    }

    /// The published organizations whose retired documents the registry holds. Their authority
    /// signs the deprecations.
    pub(super) fn retiring_organizations(&self) -> Result<Vec<String>, CliError> {
        let mut names = Vec::new();
        for document in self.retired.iter().filter(|document| self.publishes_organization(&document.id.organization)) {
            if self.exists(&index_of(document_kind(document.kind), &document.id)?) {
                names.push(document.id.organization.clone());
            }
        }
        names.sort_unstable();
        names.dedup();

        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use intents_planner::Account;
    use intents_registry_client::{CONFIG_DISCRIMINATOR, INDEX_DISCRIMINATOR, REGISTRY_PROGRAM};

    use super::*;
    use crate::lint::compile_tree;
    use crate::settings::read_settings;
    use crate::tree::{Kind, Tree};

    const SIGNER: Address = Address([1; 32]);

    /// An index of `kind` that the registry holds with version 1.0.0 live and no deprecation, in
    /// the layout of `publishing::tests::held_index`.
    fn held(kind: DocumentKind) -> Account {
        let version = [1u16.to_le_bytes(), 0u16.to_le_bytes(), 0u16.to_le_bytes()].concat();
        let fixed = [
            &INDEX_DISCRIMINATOR[..],
            &[u8::from(kind)],
            &[0; 32 * 5],
            &[0, 1],
            &version,
            &1u32.to_le_bytes(),
            &[0; 1 + 32 + 8 + 1],
            &25u32.to_le_bytes(),
        ]
        .concat();
        let data = [fixed, version, 7u64.to_le_bytes().to_vec(), vec![0, 0, 1], 7u64.to_le_bytes().to_vec()].concat();

        Account { owner: REGISTRY_PROGRAM, lamports: 1, data }
    }

    fn config() -> (Address, Account) {
        let data = [CONFIG_DISCRIMINATOR.as_slice(), &SIGNER.0, &[1], &[9; 32], &[10; 32]].concat();

        (intents_registry_client::config_address().unwrap(), Account { owner: REGISTRY_PROGRAM, lamports: 1, data })
    }

    fn id(text: &str) -> Id {
        Id::parse(text).unwrap()
    }

    /// The tree's retirements against a registry that holds the old indexes of `held_ids`.
    fn retirements(retired: &[RetiredDocument], held_ids: &[(DocumentKind, &str)]) -> Vec<String> {
        let tree = Tree::read(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../definitions")).unwrap();
        let catalog = compile_tree(&tree).catalog;
        let settings = read_settings(&tree).unwrap();
        let mut accounts: HashMap<Address, Account> = HashMap::from([config()]);
        for (kind, text) in held_ids {
            accounts.insert(index_of(*kind, &id(text)).unwrap(), held(*kind));
        }

        let sync = PublishPlan {
            catalog: &catalog,
            organizations: &[],
            retired,
            indexes: &settings.indexes,
            lists: &[],
            accounts: &accounts,
            writer: SIGNER,
            authority: SIGNER,
            organization: None,
        };

        sync.retirement_steps().unwrap().into_iter().map(|step| step.description).collect()
    }

    #[test]
    fn deprecates_each_retired_document_that_the_registry_holds() {
        let retired = [
            RetiredDocument {
                id: id("chewing.glass/token.transfer"),
                kind: Kind::Interface,
                replaced_by: Some(id("solana.org/token.transfer")),
            },
            RetiredDocument {
                id: id("chewing.glass/splToken.transfer"),
                kind: Kind::Implementation,
                replaced_by: None,
            },
            RetiredDocument {
                id: id("chewing.glass/system.token.transfer"),
                kind: Kind::Implementation,
                replaced_by: None,
            },
        ];
        let held = [
            (DocumentKind::Interface, "chewing.glass/token.transfer"),
            (DocumentKind::Implementation, "chewing.glass/splToken.transfer"),
        ];

        assert_eq!(
            retirements(&retired, &held),
            [
                "deprecate the retired chewing.glass/token.transfer, replaced by solana.org/token.transfer",
                "deprecate the retired chewing.glass/splToken.transfer",
            ]
        );
    }

    /// The tree's `retired.json` files name every document that moved to solana.org, and the story
    /// that `scope.story.sendToLabeled` replaced.
    #[test]
    fn the_tree_retires_every_document_that_moved() {
        let tree = Tree::read(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../definitions")).unwrap();
        let settings = read_settings(&tree).unwrap();
        let catalog = compile_tree(&tree).catalog;
        let moved = |document: &&RetiredDocument| {
            let name = &document.id.name;
            let at_solana = Id { organization: "solana.org".into(), name: name.clone() };
            catalog.interfaces().any(|interface| interface.id == at_solana)
                || catalog.implementations().any(|implementation| implementation.id == at_solana)
        };

        let (chewing, solana): (Vec<_>, Vec<_>) =
            settings.retired.iter().partition(|document| document.id.organization == "chewing.glass");
        let renamed: Vec<String> = solana.iter().map(|document| document.id.to_string()).collect();

        assert!(!chewing.is_empty());
        assert_eq!(chewing.iter().copied().filter(moved).count(), chewing.len());
        assert_eq!(renamed, ["solana.org/scope.story.sendToContacts", "solana.org/intents.scope.story.sendToContacts"]);
    }
}
