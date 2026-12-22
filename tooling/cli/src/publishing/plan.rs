use std::collections::{BTreeSet, HashMap};

use intents_compiler::Catalog;
use intents_planner::Account;
use intents_registry_client::{self as registry, IndexView};

use intents_spec::wire::DocumentKind;
use intents_spec::Address;

use crate::labels::LabelsList;
use crate::tree::Kind;

use super::documents::neighbour_version;
use super::labels::list_address;
use super::{
    all, organization_names, place, sorted_circuits, sorted_implementations, sorted_interfaces, Side, Step, Sync,
};

impl Sync<'_> {
    /// Every account that the steps read: each organization, index, and version account, and the
    /// program data of each builder that a version pins.
    pub fn addresses(catalog: &Catalog) -> Result<Vec<Address>, String> {
        let interfaces = sorted_interfaces(catalog)
            .into_iter()
            .map(|interface| place(DocumentKind::Interface, &interface.id, &interface.version));
        let implementations = sorted_implementations(catalog)
            .into_iter()
            .map(|implementation| place(DocumentKind::Implementation, &implementation.id, &implementation.version));
        let circuits = sorted_circuits(catalog)
            .into_iter()
            .map(|circuit| place(DocumentKind::Circuit, &circuit.id, &circuit.version));
        let places = circuits.chain(interfaces).chain(implementations).collect::<Result<Vec<_>, _>>()?;

        let config = registry::config_address().map_err(|error| error.to_string())?;

        let builders = Self::builder_addresses(catalog)?;
        let places = places.iter().flat_map(|at| [at.organization, at.index, at.version]);

        Ok(places.chain(builders).fold(vec![config], |mut unique, address| {
            if !unique.contains(&address) {
                unique.push(address);
            }

            unique
        }))
    }

    /// The version account of each held interface version beside a new one that `accounts` lacks.
    /// `publish` checks a new version against them, and only the indexes in `accounts` name them, so
    /// the plan reads them in a second batch.
    pub fn neighbour_addresses(
        catalog: &Catalog,
        accounts: &HashMap<Address, Account>,
    ) -> Result<Vec<Address>, String> {
        let neighbours = sorted_interfaces(catalog).into_iter().map(|interface| {
            let at = place(DocumentKind::Interface, &interface.id, &interface.version)?;
            let Some(account) = accounts.get(&at.index).filter(|_| !accounts.contains_key(&at.version)) else {
                return Ok(Vec::new());
            };
            let index = IndexView::parse(&account.data).map_err(|error| error.to_string())?;

            [Side::Lower, Side::Higher]
                .into_iter()
                .filter_map(|side| neighbour_version(catalog, Some(&index), &interface.id, &interface.version, side))
                .filter(|version| index.entry(version).is_some_and(|entry| !entry.removed))
                .map(|version| place(DocumentKind::Interface, &interface.id, &version).map(|at| at.version))
                .collect::<Result<Vec<_>, _>>()
        });

        let mut unread: Vec<Address> = neighbours
            .collect::<Result<Vec<_>, String>>()?
            .into_iter()
            .flatten()
            .filter(|address| !accounts.contains_key(address))
            .collect();
        unread.sort_unstable_by_key(|address| address.0);
        unread.dedup();

        Ok(unread)
    }

    /// The account of each labels list.
    pub fn list_addresses(lists: &[LabelsList]) -> Result<Vec<Address>, String> {
        lists.iter().map(list_address).collect()
    }

    /// Fails when the registry refuses any publish. The error names every refusal.
    pub fn steps(&self) -> Result<Vec<Step>, String> {
        let stale = self.stale_documents()?;
        if !stale.is_empty() {
            let lines: String = stale.iter().map(|line| format!("\n  {line}")).collect();
            return Err(format!("versions.lock.json is stale, so the plan sends nothing:{lines}"));
        }

        let refusals = self.refusals()?;

        if !refusals.is_empty() {
            let lines: String = refusals.iter().map(|refusal| format!("\n  refused: {refusal}")).collect();
            return Err(format!(
                "the registry refuses {} of the publishes, so the plan sends nothing:{lines}",
                refusals.len()
            ));
        }

        let ours = |organization: &str| self.publishes_organization(organization);
        let circuits: Vec<_> =
            sorted_circuits(self.catalog).into_iter().filter(|circuit| ours(&circuit.id.organization)).collect();
        let interfaces: Vec<_> =
            sorted_interfaces(self.catalog).into_iter().filter(|interface| ours(&interface.id.organization)).collect();
        let implementations: Vec<_> = sorted_implementations(self.catalog)
            .into_iter()
            .filter(|implementation| ours(&implementation.id.organization))
            .collect();
        let names = organization_names(&circuits, &interfaces, &implementations);
        let interface_ids: BTreeSet<_> = interfaces.iter().map(|interface| &interface.id).collect();
        let implementation_ids: BTreeSet<_> = implementations.iter().map(|implementation| &implementation.id).collect();

        let created = names.iter().filter_map(|name| self.create_organization(name)).collect::<Result<Vec<_>, _>>()?;
        let circuit_steps = all(circuits.iter().map(|circuit| self.circuit_steps(circuit)))?;
        let circuit_tails = all(circuits.iter().map(|circuit| self.index_tail(Kind::Circuit, &circuit.id)))?;
        let interface_steps = all(interfaces.iter().map(|interface| self.interface_steps(interface)))?;
        let policies = all(interface_ids.iter().map(|id| self.policy_step(id)))?;
        let versions =
            all(implementations.iter().map(|implementation| self.implementation_version_step(implementation)))?;
        let version_approvals = all(interface_ids.iter().map(|id| self.version_approval_steps(id)))?;
        let builder_pins = all(interface_ids.iter().map(|id| self.builder_pin_steps(id)))?;
        let deprecations = all(interface_ids
            .iter()
            .map(|id| self.deprecation_step(Kind::Interface, id))
            .chain(implementation_ids.iter().map(|id| self.deprecation_step(Kind::Implementation, id))))?;
        let interface_tails = all(interface_ids.iter().map(|id| self.index_tail(Kind::Interface, id)))?;
        let implementation_tails = all(implementation_ids.iter().map(|id| self.index_tail(Kind::Implementation, id)))?;

        let lists = all(self.lists.iter().filter(|list| ours(&list.organization)).map(|list| self.list_steps(list)))?;
        let moved =
            names.iter().filter_map(|name| self.move_organization_authority(name)).collect::<Result<Vec<_>, _>>()?;

        let groups = [
            created,
            circuit_steps,
            circuit_tails,
            interface_steps,
            policies,
            versions,
            version_approvals,
            builder_pins,
            deprecations,
            interface_tails,
            implementation_tails,
            lists,
            moved,
        ];

        let steps: Vec<Step> = groups.into_iter().flatten().collect();

        if !steps.is_empty() {
            names.iter().try_for_each(|name| self.check_signer(name))?;
        }

        Ok(steps)
    }

    pub(super) fn publishes_organization(&self, organization: &str) -> bool {
        self.organization.is_none_or(|only| only == organization)
    }
}
