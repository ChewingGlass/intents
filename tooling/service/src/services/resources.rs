//! The registry as JSON resources: organizations, interfaces, implementations, and each published
//! version with its document in the definition format that `definitions` uses.
//!
//! A list reads the organizations and indexes of the registry listing (`listing.rs`) through the
//! cache, then the document that names each index. The follower keeps the first two current and the
//! documents are pinned, so a list after the start-up read makes no RPC call. A single index or
//! version reads only the addresses that its organization, name, and version derive.

use crate::ErrorCode;
use std::collections::HashMap;

use serde_json::{json, Map, Value};

use intents_chain::{CachedRpc, Freshness, ProgramAccount};
use intents_client::json::{base58, base64};
use intents_compiler::{
    decompile_circuit, decompile_implementation, decompile_interface, implementation_restrictions, Id, Organizations,
};
use intents_planner::Account;
use intents_registry_client::{
    config_address, scope_defaults_address, version_address, ConfigView, Deprecation, IndexView, OrganizationView,
    VersionEntry, INDEX_DISCRIMINATOR, ORGANIZATION_DISCRIMINATOR, REGISTRY_PROGRAM,
};
use intents_spec::registry::scope::{ScopeDefaults, ScopeEntry};

use crate::listing::RegistryListing;
use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::{Address, Circuit, Implementation, Interface, RecipeKind};

use crate::builder_program::BuilderFacts;
use crate::verified_builds::VerifiedBuilds;

use crate::error::ServiceError;
use crate::registry::{released, IndexKey, Registry, VersionChoice};

/// Every organization and index that the registry holds, with the name of each index.
struct Snapshot {
    organizations: Vec<ProgramAccount>,
    indexes: Vec<NamedIndex>,
}

pub(crate) struct NamedIndex {
    pub(crate) address: Address,
    pub(crate) data: Vec<u8>,
    pub(crate) id: Option<Id>,
    /// The shown version's document, which names the index.
    pub(crate) document: Option<Vec<u8>>,
}

/// Every index of the registry listing, each with its id and its shown version's document.
pub(crate) async fn named_indexes(
    chain: &CachedRpc,
    listing: &RegistryListing,
) -> Result<Vec<NamedIndex>, ServiceError> {
    Ok(Snapshot::read(chain, listing).await?.indexes)
}

/// `GET /v1/registry`: the config, the rules that each new wallet scope starts with, and every
/// organization, interface, and implementation, without documents. With the authorities of each
/// organization and index, a client can leave out the administration actions that an address
/// cannot sign.
pub async fn registry(chain: &CachedRpc, listing: &RegistryListing) -> Result<Value, ServiceError> {
    let snapshot = Snapshot::read(chain, listing).await?;

    Ok(json!({
        "config": config_json(chain).await?,
        "scopeDefaults": scope_defaults_json(chain).await?,
        "organizations": snapshot.organizations(),
        "interfaces": snapshot.summaries(DocumentKind::Interface, None),
        "implementations": snapshot.summaries(DocumentKind::Implementation, None),
        "circuits": snapshot.summaries(DocumentKind::Circuit, None),
    }))
}

pub async fn organizations(chain: &CachedRpc, listing: &RegistryListing) -> Result<Value, ServiceError> {
    let organizations = listed(chain, &listing.get()?.organizations, &ORGANIZATION_DISCRIMINATOR).await?;

    Ok(json!({ "organizations": organizations.iter().filter_map(organization_json).collect::<Vec<_>>() }))
}

pub async fn kind_list(
    chain: &CachedRpc,
    listing: &RegistryListing,
    kind: DocumentKind,
) -> Result<Value, ServiceError> {
    let snapshot = Snapshot::read(chain, listing).await?;

    Ok(json!({ list_key(kind): snapshot.summaries(kind, None) }))
}

/// The implementations of one interface, approved or not, each with whether the interface approves it.
pub async fn implementations_of(
    chain: &CachedRpc,
    listing: &RegistryListing,
    interface: &Id,
) -> Result<Value, ServiceError> {
    let index = Registry { chain }.indexes(vec![IndexKey::interface(interface)]).await?;
    let address =
        index.first().map(|index| index.address).ok_or_else(|| unknown(DocumentKind::Interface, interface))?;
    let snapshot = Snapshot::read(chain, listing).await?;

    Ok(json!({ "implementations": snapshot.summaries(DocumentKind::Implementation, Some(&address)) }))
}

/// One interface or implementation index, by its id.
pub async fn index(chain: &CachedRpc, key: IndexKey) -> Result<Value, ServiceError> {
    let id = key.id.clone();
    let kind = key.kind;
    let index = Registry { chain }.indexes(vec![key]).await?.pop().ok_or_else(|| unknown(kind, &id))?;
    let view = index.view()?;
    let replacement: Vec<Address> =
        view.deprecation().and_then(|deprecation| deprecation.replaced_by).into_iter().collect();
    let deprecation = deprecation_json(view.deprecation(), &index_ids(chain, &replacement).await?);

    let mut summary = match kind {
        DocumentKind::Interface => interface_summary(&id, &index.address, &view),
        DocumentKind::Circuit => circuit_summary(&id, &index.address, &view),
        DocumentKind::Implementation
        | DocumentKind::Intent
        | DocumentKind::GuardConfig
        | DocumentKind::GuardCounter => {
            let interface = interface_of(chain, &view, &index.address).await?;

            implementation_summary(&id, &index.address, &view, interface.as_ref(), None)
        }
    };
    if let Some(summary) = summary.as_object_mut() {
        summary.insert("deprecation".to_owned(), deprecation);
        summary.insert("paused".to_owned(), view.paused().into());
    }

    Ok(summary)
}

/// The interface that an implementation index names: its id, and whether it approves the index.
struct NamedInterface {
    id: Id,
    approves: bool,
}

/// `implementation_address` is the implementation index, which the interface's approved list names.
async fn interface_of(
    chain: &CachedRpc,
    implementation: &IndexView<'_>,
    implementation_address: &Address,
) -> Result<Option<NamedInterface>, ServiceError> {
    let interface_address = *implementation.interface();
    let Some(Some(account)) = chain.accounts(&[interface_address], Freshness::Live).await?.into_iter().next() else {
        return Ok(None);
    };

    let Ok(view) = IndexView::parse(&account.data) else { return Ok(None) };
    let Some(entry) = shown(&view) else { return Ok(None) };

    let choice = VersionChoice::of(&view, &entry)?;
    let reads = [choice.address()?, *view.organization()];
    let mut accounts = chain.accounts(&reads, Freshness::Published).await?.into_iter();
    let document = choice.document(accounts.next().flatten())?;
    let organization = accounts.next().flatten().and_then(|account| organization_name(&account.data));

    let name = Interface::parse(&document).ok().and_then(|interface| interface.name().ok().map(text));
    let id = organization.zip(name).map(|(organization, name)| Id { organization, name });

    Ok(id.map(|id| NamedInterface { id, approves: view.approves(implementation_address) }))
}

/// One published version, with its document as JSON and as the registry's bytes. An
/// implementation's version also has its builder program's facts and the pin of its index.
pub async fn version(
    chain: &CachedRpc,
    builds: &VerifiedBuilds,
    key: IndexKey,
    version: SemverV1,
) -> Result<Value, ServiceError> {
    let id = key.id.clone();
    let kind = key.kind;
    let index = Registry { chain }.indexes(vec![key]).await?.pop().ok_or_else(|| unknown(kind, &id))?;
    let view = index.view()?;
    let entry = view.entry(&version).ok_or_else(|| no_version(&id, version))?;

    if entry.removed {
        return Err(ServiceError::refused(ErrorCode::Removed, format!("{id}@{} was removed", version)));
    }

    let replacement: Vec<Address> =
        view.deprecation().and_then(|deprecation| deprecation.replaced_by).into_iter().collect();
    let deprecation = deprecation_json(view.deprecation(), &index_ids(chain, &replacement).await?);
    let choice = VersionChoice::of(&view, &entry)?;
    let address = choice.address()?;
    let bytes = Registry { chain }.documents(&[choice]).await?.pop().ok_or_else(|| no_version(&id, version))?;
    let document = match kind {
        DocumentKind::Interface => interface_document(chain, &bytes, &id, &view).await?,
        DocumentKind::Circuit => circuit_document(&bytes, &id, &view)?,
        DocumentKind::Implementation
        | DocumentKind::Intent
        | DocumentKind::GuardConfig
        | DocumentKind::GuardCounter => implementation_document(chain, &bytes, &id, &view).await?,
    };

    let mut answer = json!({
        "id": id.to_string(),
        "version": version.to_string(),
        "address": base58(&address),
        "publishSlot": entry.publish_slot.to_string(),
        "approved": entry.approved,
        "removed": entry.removed,
        "tier": entry.tier,
        "deprecation": deprecation,
        "paused": view.paused(),
        "document": document,
        "bytes": base64(&bytes),
    });
    if let (Some(fields), DocumentKind::Implementation) = (answer.as_object_mut(), kind) {
        let builder = match builder_of(&bytes) {
            Some(program) => Some(BuilderFacts { chain, builds }.read(&program).await),
            None => None,
        };
        let pin = view
            .builder_pin(&version)
            .map(|pin| json!({ "program": base58(&pin.program), "deploymentSlot": pin.deployment_slot }));

        fields.insert("builder".to_owned(), json!(builder));
        fields.insert("builderPin".to_owned(), json!(pin));
    }

    Ok(answer)
}

/// The builder program of a program recipe.
fn builder_of(document: &[u8]) -> Option<Address> {
    let implementation = Implementation::parse(document).ok()?;

    (implementation.recipe().ok()? == RecipeKind::Program).then(|| implementation.builder().ok().copied()).flatten()
}

fn circuit_document(bytes: &[u8], id: &Id, view: &IndexView<'_>) -> Result<Value, ServiceError> {
    let organizations = Organizations::from([(*view.organization(), id.organization.clone())]);

    decompile_circuit(bytes, &organizations).map_err(ServiceError::bad_document)
}

/// An interface can name a label list and read interfaces of other organizations, so one read gives
/// the name of each.
async fn interface_document(
    chain: &CachedRpc,
    bytes: &[u8],
    id: &Id,
    view: &IndexView<'_>,
) -> Result<Value, ServiceError> {
    let interface = Interface::parse(bytes).map_err(ServiceError::bad_document)?;
    let reads = interface.reads().map_err(ServiceError::bad_document)?;
    let named: Vec<Address> = reads
        .iter()
        .map(|read| read.interface.id.publisher)
        .chain([*interface.suggestions_owner()])
        .filter(|publisher| *publisher != Address::default() && publisher != view.organization())
        .collect();

    let mut organizations = organization_names(chain, named).await?;
    organizations.insert(*view.organization(), id.organization.clone());

    decompile_interface(bytes, &organizations).map_err(ServiceError::bad_document)
}

/// The name of each publisher that is an organization of the registry.
pub(crate) async fn organization_names(
    chain: &CachedRpc,
    publishers: Vec<Address>,
) -> Result<Organizations, ServiceError> {
    if publishers.is_empty() {
        return Ok(Organizations::new());
    }

    let accounts = chain.accounts(&publishers, Freshness::Published).await?;

    Ok(publishers
        .into_iter()
        .zip(accounts)
        .filter_map(|(publisher, account)| Some((publisher, organization_name(&account?.data)?)))
        .collect())
}

/// An implementation names its interface's inputs by position, so the interface version that it
/// implements is read with it, and the organization of that interface for its id.
async fn implementation_document(
    chain: &CachedRpc,
    bytes: &[u8],
    id: &Id,
    view: &IndexView<'_>,
) -> Result<Value, ServiceError> {
    let implementation = Implementation::parse(bytes).map_err(ServiceError::bad_document)?;
    let implements = implementation.implements();
    let interface_address =
        version_address(DocumentKind::Interface, &implements.publisher, &implements.name_hash, &implements.version)
            .map_err(|error| ServiceError::invalid_request(error.to_string()))?;

    let circuit_publisher = implementation.shielded().ok().flatten().map(|doc| doc.circuit.id.publisher);
    let reads: Vec<Address> = [interface_address, implements.publisher].into_iter().chain(circuit_publisher).collect();
    let mut accounts = chain.accounts(&reads, Freshness::Published).await?.into_iter();
    let interface_choice = VersionChoice {
        kind: DocumentKind::Interface,
        organization: implements.publisher,
        name_hash: implements.name_hash,
        version: implements.version,
    };
    let interface = interface_choice.document(accounts.next().flatten())?;
    let publisher = accounts.next().flatten().and_then(|account| organization_name(&account.data));
    let circuit_organization = accounts.next().flatten().and_then(|account| organization_name(&account.data));

    let organizations: Organizations = [(*view.organization(), id.organization.clone())]
        .into_iter()
        .chain(publisher.map(|name| (implements.publisher, name)))
        .chain(circuit_publisher.zip(circuit_organization))
        .collect();

    decompile_implementation(bytes, &interface, &organizations).map_err(ServiceError::bad_document)
}

impl Snapshot {
    /// The organizations and indexes, then one read of the document that names each index.
    async fn read(chain: &CachedRpc, listing: &RegistryListing) -> Result<Self, ServiceError> {
        let listed_now = listing.get()?;
        let organizations = listed(chain, &listed_now.organizations, &ORGANIZATION_DISCRIMINATOR).await?;
        let indexes = listed(chain, &listed_now.indexes, &INDEX_DISCRIMINATOR).await?;
        let names: HashMap<Address, String> = organizations
            .iter()
            .filter_map(|listed| Some((listed.address, organization_name(&listed.account.data)?)))
            .collect();

        let choices: Vec<Option<VersionChoice>> = indexes
            .iter()
            .map(|index| {
                let view = IndexView::parse(&index.account.data).ok()?;

                VersionChoice::of(&view, &shown(&view)?).ok()
            })
            .collect();
        let documents = documents(chain, &choices).await?;

        let named = indexes
            .into_iter()
            .zip(documents)
            .map(|(index, document)| {
                let organization =
                    IndexView::parse(&index.account.data).ok().and_then(|view| names.get(view.organization()).cloned());
                let name = document.as_deref().and_then(document_name);
                let id = organization.zip(name).map(|(organization, name)| Id { organization, name });

                NamedIndex { address: index.address, data: index.account.data, id, document }
            })
            .collect();

        Ok(Self { organizations, indexes: named })
    }

    fn organizations(&self) -> Vec<Value> {
        self.organizations.iter().filter_map(organization_json).collect()
    }

    /// Each index of `kind` that has a name. With `interface`, only the implementations of it.
    fn summaries(&self, kind: DocumentKind, interface: Option<&Address>) -> Vec<Value> {
        let ids = self.ids();

        self.indexes
            .iter()
            .filter_map(|index| Some((index, IndexView::parse(&index.data).ok()?, index.id.as_ref()?)))
            .filter(|(_, view, _)| view.kind() == Ok(kind))
            .filter(|(_, view, _)| interface.is_none_or(|address| view.interface() == address))
            .map(|(index, view, id)| {
                let mut summary = match kind {
                    DocumentKind::Interface => interface_summary(id, &index.address, &view),
                    DocumentKind::Circuit => circuit_summary(id, &index.address, &view),
                    DocumentKind::Implementation
                    | DocumentKind::Intent
                    | DocumentKind::GuardConfig
                    | DocumentKind::GuardCounter => implementation_summary(
                        id,
                        &index.address,
                        &view,
                        self.interface(&view, &index.address).as_ref(),
                        index.document.as_deref(),
                    ),
                };
                if let Some(summary) = summary.as_object_mut() {
                    summary.insert("deprecation".to_owned(), deprecation_json(view.deprecation(), &ids));
                    summary.insert("paused".to_owned(), view.paused().into());
                }

                summary
            })
            .collect()
    }

    /// The id of each index that has a name, by its address.
    fn ids(&self) -> HashMap<Address, Id> {
        self.indexes.iter().filter_map(|index| Some((index.address, index.id.clone()?))).collect()
    }

    fn interface(&self, implementation: &IndexView<'_>, implementation_address: &Address) -> Option<NamedInterface> {
        let interface = self.indexes.iter().find(|index| index.address == *implementation.interface())?;
        let view = IndexView::parse(&interface.data).ok()?;

        Some(NamedInterface { id: interface.id.clone()?, approves: view.approves(implementation_address) })
    }
}

/// The accounts at `addresses` that the registry owns and whose data starts with `discriminator`.
async fn listed(
    chain: &CachedRpc,
    addresses: &[Address],
    discriminator: &[u8],
) -> Result<Vec<ProgramAccount>, ServiceError> {
    let accounts = chain.accounts(addresses, Freshness::Live).await?;

    Ok(addresses
        .iter()
        .zip(accounts)
        .filter_map(|(address, account)| Some(ProgramAccount { address: *address, account: account? }))
        .filter(|listed| listed.account.owner == REGISTRY_PROGRAM && listed.account.data.starts_with(discriminator))
        .collect())
}

/// The id of each index at `addresses`: one read of the indexes, then one of their organizations
/// and shown documents. It reads nothing when `addresses` is empty, so a request that names no
/// deprecated document pays nothing.
pub async fn index_ids(chain: &CachedRpc, addresses: &[Address]) -> Result<HashMap<Address, Id>, ServiceError> {
    if addresses.is_empty() {
        return Ok(HashMap::new());
    }

    let indexes = listed(chain, addresses, &INDEX_DISCRIMINATOR).await?;
    let choices: Vec<(Address, Address, VersionChoice)> = indexes
        .iter()
        .filter_map(|index| {
            let view = IndexView::parse(&index.account.data).ok()?;

            Some((index.address, *view.organization(), VersionChoice::of(&view, &shown(&view)?).ok()?))
        })
        .collect();
    let reads = choices
        .iter()
        .map(|(_, organization, choice)| Ok([*organization, choice.address()?]))
        .collect::<Result<Vec<_>, ServiceError>>()?
        .concat();
    let accounts = chain.accounts(&reads, Freshness::Published).await?;

    Ok(choices
        .iter()
        .zip(accounts.as_chunks::<2>().0)
        .filter_map(|((address, _, choice), [organization, version])| {
            let organization = organization_name(&organization.as_ref()?.data)?;
            let name = document_name(&choice.document(version.clone()).ok()?)?;

            Some((*address, Id { organization, name }))
        })
        .collect())
}

/// `null`, or the replacement's id and the end of life as a UTC time.
pub fn deprecation_json(deprecation: Option<Deprecation>, ids: &HashMap<Address, Id>) -> Value {
    let Some(deprecation) = deprecation else {
        return Value::Null;
    };
    let replaced_by = deprecation.replaced_by.map(|address| match ids.get(&address) {
        Some(id) => id.to_string(),
        None => base58(&address),
    });

    json!({
        "replacedBy": replaced_by,
        "endOfLife": deprecation.end_of_life.map(|seconds| intents_planner::utc_time(seconds).as_str().to_owned()),
    })
}

/// What a caller of a deprecated document reads: its id, its replacement, and its end of life.
pub fn deprecation_warning(id: &str, deprecation: &Value) -> String {
    let replacement = deprecation["replacedBy"].as_str().map(|replacement| format!(". Use {replacement} instead"));
    let end_of_life = deprecation["endOfLife"].as_str().map(|time| format!(". Its publisher supports it until {time}"));

    format!("{id} is deprecated{}{}", replacement.unwrap_or_default(), end_of_life.unwrap_or_default())
}

/// The document of each choice, in one call. A choice that is `None` reads nothing.
async fn documents(chain: &CachedRpc, choices: &[Option<VersionChoice>]) -> Result<Vec<Option<Vec<u8>>>, ServiceError> {
    let present: Vec<VersionChoice> = choices.iter().flatten().cloned().collect();
    let mut read = Registry { chain }.documents(&present).await?.into_iter();

    Ok(choices.iter().map(|choice| choice.as_ref().and_then(|_| read.next())).collect())
}

fn interface_summary(id: &Id, address: &Address, view: &IndexView<'_>) -> Value {
    let mut summary = index_fields(id, address, view);
    summary.insert("approveAuthority".to_owned(), json!(base58(view.approve_authority())));
    summary.insert("approveNewVersions".to_owned(), json!(view.approve_new_versions()));

    Value::Object(summary)
}

fn circuit_summary(id: &Id, address: &Address, view: &IndexView<'_>) -> Value {
    Value::Object(index_fields(id, address, view))
}

fn index_fields(id: &Id, address: &Address, view: &IndexView<'_>) -> Map<String, Value> {
    let fields = [
        ("id", json!(id.to_string())),
        ("organization", json!(id.organization)),
        ("name", json!(id.name)),
        ("address", json!(base58(address))),
        ("head", json!(view.head().map(|version| version.to_string()))),
        ("versions", json!(view.versions().map(version_json).collect::<Vec<_>>())),
        ("updateAuthority", json!(base58(view.update_authority()))),
    ];

    fields.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}

/// `document` is the shown version's, whose `restrictions` the summary holds. Without it they are
/// `null`.
fn implementation_summary(
    id: &Id,
    address: &Address,
    view: &IndexView<'_>,
    interface: Option<&NamedInterface>,
    document: Option<&[u8]>,
) -> Value {
    let restrictions = document.and_then(|bytes| implementation_restrictions(bytes).ok());

    json!({
        "id": id.to_string(),
        "organization": id.organization,
        "name": id.name,
        "programName": program_name(id),
        "restrictions": restrictions,
        "address": base58(address),
        "interface": interface.map(|interface| interface.id.to_string()),
        "approved": interface.is_some_and(|interface| interface.approves),
        "head": view.head().map(|version| version.to_string()),
        "versions": view.versions().map(version_json).collect::<Vec<_>>(),
        "updateAuthority": base58(view.update_authority()),
    })
}

/// The head, or the newest version that is not removed when the index has no head.
pub(crate) fn shown(view: &IndexView<'_>) -> Option<VersionEntry> {
    released(view).or_else(|| view.versions().filter(|entry| !entry.removed).last())
}

fn document_name(document: &[u8]) -> Option<String> {
    let name = match (Interface::parse(document), Implementation::parse(document)) {
        (Ok(interface), _) => interface.name().ok(),
        (_, Ok(implementation)) => implementation.name().ok(),
        _ => Circuit::parse(document).ok()?.name().ok(),
    };

    name.map(text)
}

/// The prefix of an implementation's name that its program file calls `programName`, such as
/// `kamino` of `kamino.vault.deposit`.
fn program_name(id: &Id) -> &str {
    id.name.split('.').next().unwrap_or_default()
}

/// The rules of the registry's scope defaults and their maximum message age, or `null` before the
/// admin writes them.
async fn scope_defaults_json(chain: &CachedRpc) -> Result<Value, ServiceError> {
    let address = scope_defaults_address().map_err(ServiceError::bad_document)?;
    let mut accounts = chain.accounts(&[address], Freshness::Live).await?.into_iter();
    let Some(account) = accounts.next().flatten().filter(|account| account.owner == REGISTRY_PROGRAM) else {
        return Ok(Value::Null);
    };
    let defaults = ScopeDefaults::parse(&account.data).map_err(ServiceError::bad_document)?;
    let rules = defaults.entries.iter().map(ScopeEntry::rule).collect::<Result<Vec<_>, _>>();

    Ok(json!({
        "rules": rules.map_err(ServiceError::bad_document)?,
        "maximumAge": defaults.header.maximum_age.get(),
    }))
}

/// The registry config. The listing returns `null` before the config exists.
async fn config_json(chain: &CachedRpc) -> Result<Value, ServiceError> {
    let address = config_address().map_err(ServiceError::bad_document)?;
    let mut accounts = chain.accounts(&[address], Freshness::Live).await?.into_iter();
    let owned = |account: Option<Account>| account.filter(|account| account.owner == REGISTRY_PROGRAM);
    let Some(account) = owned(accounts.next().flatten()) else { return Ok(Value::Null) };
    let config = ConfigView::parse(&account.data).map_err(ServiceError::bad_document)?;

    Ok(json!({
        "admin": base58(config.admin()),
        "organizationsGated": config.organizations_gated(),
        "definitionPauseAuthority": base58(config.pause_authority()),
        "definitionPauseAdmin": base58(config.pause_admin()),
    }))
}

fn organization_json(listed: &ProgramAccount) -> Option<Value> {
    let view = OrganizationView::parse(&listed.account.data).ok()?;

    Some(
        json!({ "name": view.name().ok()?, "address": base58(&listed.address), "authority": base58(view.authority()) }),
    )
}

pub(crate) fn organization_name(data: &[u8]) -> Option<String> {
    OrganizationView::parse(data).ok()?.name().ok().map(str::to_owned)
}

fn version_json(entry: VersionEntry) -> Value {
    json!({
        "version": entry.version.to_string(),
        "publishSlot": entry.publish_slot.to_string(),
        "approved": entry.approved,
        "removed": entry.removed,
        "tier": entry.tier,
    })
}

fn list_key(kind: DocumentKind) -> &'static str {
    match kind {
        DocumentKind::Interface => "interfaces",
        DocumentKind::Circuit => "circuits",
        DocumentKind::Implementation
        | DocumentKind::Intent
        | DocumentKind::GuardConfig
        | DocumentKind::GuardCounter => "implementations",
    }
}

fn unknown(kind: DocumentKind, id: &Id) -> ServiceError {
    let (code, noun) = match kind {
        DocumentKind::Interface => (ErrorCode::UnknownInterface, "interface"),
        DocumentKind::Circuit => (ErrorCode::UnknownCircuit, "circuit"),
        DocumentKind::Implementation
        | DocumentKind::Intent
        | DocumentKind::GuardConfig
        | DocumentKind::GuardCounter => (ErrorCode::UnknownImplementation, "implementation"),
    };

    ServiceError::not_found(code, format!("the registry holds no {noun} `{id}`"))
}

fn no_version(id: &Id, version: SemverV1) -> ServiceError {
    ServiceError::not_found(ErrorCode::NoVersion, format!("the registry holds no version {} of {id}", version))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_replacement_and_the_end_of_life_of_a_deprecated_document() {
        let replacement = Address([3; 32]);
        let ids =
            HashMap::from([(replacement, Id { organization: "chewing.glass".into(), name: "new-transfer".into() })]);
        let deprecation = Deprecation { replaced_by: Some(replacement), end_of_life: Some(1_814_313_600) };
        let json = deprecation_json(Some(deprecation), &ids);

        assert_eq!(json, json!({ "replacedBy": "chewing.glass/new-transfer", "endOfLife": "2027-06-30T00:00:00Z" }));
        assert_eq!(
            deprecation_warning("chewing.glass/old-transfer@1.0.0", &json),
            "chewing.glass/old-transfer@1.0.0 is deprecated. Use chewing.glass/new-transfer instead. Its publisher supports it until 2027-06-30T00:00:00Z"
        );
        assert_eq!(deprecation_json(None, &ids), Value::Null);
    }

    fn config_answer(owner: &Address, data: &[u8]) -> Value {
        use base64::Engine as _;

        let data = base64::engine::general_purpose::STANDARD.encode(data);
        let account = json!({ "lamports": 1, "data": [data, "base64"], "owner": base58(owner), "executable": false, "rentEpoch": 0 });

        json!({ "context": { "slot": 5 }, "value": [account] })
    }

    #[tokio::test]
    async fn the_config_lists_the_gate_and_all_three_roles() {
        use solana_rpc_client_api::request::RpcRequest;

        let admin = Address([6; 32]);
        let pauser = Address([8; 32]);
        let pause_admin = Address([9; 32]);
        let data =
            [intents_registry_client::CONFIG_DISCRIMINATOR.as_slice(), &admin.0, &[1], &pauser.0, &pause_admin.0]
                .concat();
        let config = |owner: &Address| {
            let mocks = [(RpcRequest::GetMultipleAccounts, config_answer(owner, &data))];
            let service = crate::tests::service_with(mocks.into_iter().collect());

            async move { config_json(&service.chain).await.unwrap() }
        };

        let listed = json!({
            "admin": base58(&admin),
            "organizationsGated": true,
            "definitionPauseAuthority": base58(&pauser),
            "definitionPauseAdmin": base58(&pause_admin),
        });
        assert_eq!(config(&REGISTRY_PROGRAM).await, listed);
        assert_eq!(config(&Address([10; 32])).await, Value::Null);
    }
}
