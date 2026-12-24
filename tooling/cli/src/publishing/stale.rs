//! The version lock is stale when the registry holds a newer version of a document than the tree.
//! Another checkout published it, and a version that `intents compile` computes here could repeat
//! a number that the registry already holds with other bytes.

use std::collections::BTreeMap;

use intents_compiler::Id;
use intents_spec::wire::{DocumentKind, SemverV1};

use super::{index_of, sorted_circuits, sorted_implementations, sorted_interfaces, Sync};

use crate::error::CliError;

impl Sync<'_> {
    /// One line for each document of ours whose index holds a version above the tree's highest.
    pub(super) fn stale_documents(&self) -> Result<Vec<String>, CliError> {
        let circuits = sorted_circuits(self.catalog)
            .into_iter()
            .map(|circuit| (DocumentKind::Circuit, &circuit.id, circuit.version));
        let interfaces = sorted_interfaces(self.catalog)
            .into_iter()
            .map(|interface| (DocumentKind::Interface, &interface.id, interface.version));
        let implementations = sorted_implementations(self.catalog)
            .into_iter()
            .map(|implementation| (DocumentKind::Implementation, &implementation.id, implementation.version));

        let highest = circuits
            .chain(interfaces)
            .chain(implementations)
            .filter(|(_, id, _)| self.publishes_organization(&id.organization))
            .fold(
                BTreeMap::<(u8, String), (DocumentKind, &Id, SemverV1)>::new(),
                |mut highest, (kind, id, version)| {
                    let slot = highest.entry((u8::from(kind), id.to_string())).or_insert((kind, id, version));
                    slot.2 = slot.2.max(version);
                    highest
                },
            );

        highest.into_values().filter_map(|(kind, id, version)| self.newer_held(kind, id, version).transpose()).collect()
    }

    fn newer_held(&self, kind: DocumentKind, id: &Id, version: SemverV1) -> Result<Option<String>, CliError> {
        let index = self.index(&index_of(kind, id)?)?;
        let held =
            index.and_then(|view| view.versions().map(|entry| entry.version).max()).filter(|held| *held > version);

        Ok(held.map(|held| format!("{id}: the registry holds {held}, and the tree's highest version is {version}")))
    }
}
