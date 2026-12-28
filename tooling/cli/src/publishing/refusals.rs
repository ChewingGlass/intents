//! The publishes that the registry refuses, found before any transaction. Each check is one that
//! `publish` runs and that the registry's accounts decide: a removed version, the index's update
//! authority, the interface version that an implementation names, and the layout of the interface
//! versions beside a new one. The compiler already checks the limits, the names and the versions in
//! the catalog.

use intents_client::json::base58;
use intents_compiler::{CompiledCircuit, CompiledImplementation, CompiledInterface, Id};
use intents_registry_client::{IndexView, VERSION_DOCUMENT_OFFSET};

use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::{check_minor_successor, Address, Interface};

use super::documents::neighbour_version;
use super::{
    implemented_index, place, sorted_circuits, sorted_implementations, sorted_interfaces, Place, PublishPlan, Side,
};

use crate::error::CliError;

impl PublishPlan<'_> {
    /// One line for each new version that `publish` refuses, with the registry's error.
    pub(super) fn refusals(&self) -> Result<Vec<String>, CliError> {
        let ours = |organization: &str| self.publishes_organization(organization);
        let circuits = sorted_circuits(self.catalog)
            .into_iter()
            .filter(|circuit| ours(&circuit.id.organization))
            .map(|circuit| self.circuit_refusal(circuit));
        let interfaces = sorted_interfaces(self.catalog)
            .into_iter()
            .filter(|interface| ours(&interface.id.organization))
            .map(|interface| self.interface_refusal(interface));
        let implementations = sorted_implementations(self.catalog)
            .into_iter()
            .filter(|implementation| ours(&implementation.id.organization))
            .map(|implementation| self.implementation_refusal(implementation));

        let refusals = circuits.chain(interfaces).chain(implementations).collect::<Result<Vec<_>, CliError>>()?;

        Ok(refusals.into_iter().flatten().collect())
    }

    fn circuit_refusal(&self, circuit: &CompiledCircuit) -> Result<Option<String>, CliError> {
        let at = place(DocumentKind::Circuit, &circuit.id, &circuit.version)?;
        if self.exists(&at.version) {
            return Ok(None);
        }

        Ok(self.index_refusal(&at, &circuit.version)?.map(|reason| refused(&circuit.id, &circuit.version, &reason)))
    }

    fn interface_refusal(&self, interface: &CompiledInterface) -> Result<Option<String>, CliError> {
        let at = place(DocumentKind::Interface, &interface.id, &interface.version)?;
        if self.exists(&at.version) {
            return Ok(None);
        }

        let reason = match self.index_refusal(&at, &interface.version)? {
            Some(reason) => Some(reason),
            None => self.layout_refusal(interface, &at)?,
        };

        Ok(reason.map(|reason| refused(&interface.id, &interface.version, &reason)))
    }

    /// The interface index must list the lowest version that the implementation implements, live,
    /// or an earlier step must publish it.
    fn implementation_refusal(&self, implementation: &CompiledImplementation) -> Result<Option<String>, CliError> {
        let at = place(DocumentKind::Implementation, &implementation.id, &implementation.version)?;
        if self.exists(&at.version) {
            return Ok(None);
        }

        let implements = &implementation.implements;
        let entry = self.index(&implemented_index(implementation)?)?.and_then(|index| index.entry(&implements.version));
        let planned = self.catalog.interfaces().any(|interface| {
            interface.document_id == *implements && self.publishes_organization(&interface.id.organization)
        });

        let reason = match (self.index_refusal(&at, &implementation.version)?, entry) {
            (Some(reason), _) => Some(reason),
            (None, _) if self.links_another_interface(&at, implementation)? => Some(
                "WrongAccount: the index of this implementation links to another interface. Publish it under a new name"
                    .to_owned(),
            ),
            (None, Some(entry)) if entry.removed => {
                Some(format!("VersionRemoved: the registry removed {} of the interface", implements.version))
            }
            (None, Some(_)) => None,
            (None, None) => (!planned).then(|| {
                format!("InterfaceVersionNotPublished: no step publishes {} of the interface", implements.version)
            }),
        };

        Ok(reason.map(|reason| refused(&implementation.id, &implementation.version, &reason)))
    }

    /// An implementation index stays linked to the interface index that its first version named, so
    /// a version that implements another interface does not publish under it.
    fn links_another_interface(&self, at: &Place, implementation: &CompiledImplementation) -> Result<bool, CliError> {
        let Some(index) = self.index(&at.index)? else { return Ok(false) };

        Ok(*index.interface() != implemented_index(implementation)?)
    }

    /// The checks on the index that `publish` runs for every kind. A removed version keeps its
    /// entry and loses its account.
    fn index_refusal(&self, at: &Place, version: &SemverV1) -> Result<Option<String>, CliError> {
        let Some(index) = self.index(&at.index)? else { return Ok(None) };

        if index.entry(version).is_some_and(|entry| entry.removed) {
            return Ok(Some("VersionRemoved: the registry removed this version".to_owned()));
        }

        let update_authority = *index.update_authority();
        let authorized = update_authority == Address::default() || update_authority == self.authority;

        Ok((!authorized).then(|| {
            format!(
                "WrongAuthority: the update authority is {}, not {}",
                base58(&update_authority),
                base58(&self.authority)
            )
        }))
    }

    /// `check_minor_successor` against the versions on each side in the major, as `publish` runs it.
    /// A removed one has no document to check against.
    fn layout_refusal(&self, interface: &CompiledInterface, at: &Place) -> Result<Option<String>, CliError> {
        let new = Interface::parse(&interface.bytes).map_err(|error| format!("{}: {error}", interface.id))?;
        let index = self.index(&at.index)?;
        let neighbours = [Side::Lower, Side::Higher].into_iter().filter_map(|side| {
            neighbour_version(self.catalog, index.as_ref(), &interface.id, &interface.version, side)
                .map(|version| (side, version))
        });

        for (side, version) in neighbours {
            if index.as_ref().and_then(|index| index.entry(&version)).is_some_and(|entry| entry.removed) {
                return Ok(Some(format!("VersionRemoved: the registry removed {version}, the version beside it")));
            }

            let neighbour = self.neighbour_interface(&interface.id, &version, index.as_ref())?;
            let checked = match side {
                Side::Lower => check_minor_successor(&neighbour, &new),
                Side::Higher => check_minor_successor(&new, &neighbour),
            };

            if let Err(error) = checked {
                return Ok(Some(format!("IncompatibleVersion: against {version}, {error}")));
            }
        }

        Ok(None)
    }

    /// The registry's document of a version that it holds, or the catalog's document of a version
    /// that an earlier step publishes.
    fn neighbour_interface(
        &self,
        id: &Id,
        version: &SemverV1,
        index: Option<&IndexView<'_>>,
    ) -> Result<Interface<'_>, CliError> {
        let label = format!("{id}@{version}");

        if index.is_some_and(|index| index.entry(version).is_some()) {
            let at = place(DocumentKind::Interface, id, version)?;
            let account = self.accounts.get(&at.version).ok_or_else(|| format!("the plan did not read {label}"))?;
            let document = account.data.get(VERSION_DOCUMENT_OFFSET..).ok_or_else(|| format!("{label} is short"))?;

            return Interface::parse_published(document).map_err(|error| format!("{label}: {error}").into());
        }

        let planned = self.catalog.interface_versions(id).find(|interface| interface.version == *version);
        let planned = planned.ok_or_else(|| format!("the catalog lacks {label}"))?;

        Interface::parse(&planned.bytes).map_err(|error| format!("{label}: {error}").into())
    }
}

fn refused(id: &Id, version: &SemverV1, reason: &str) -> String {
    format!("publish {id}@{version}: {reason}")
}
