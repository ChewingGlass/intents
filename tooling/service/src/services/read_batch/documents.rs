//! The documents of a batch: the indexes, then the approved implementation indexes of the reads
//! that name no implementation, then the versions and their organizations, three calls in all.

use crate::ErrorCode;
use intents_planner::VersionAge;
use std::collections::HashMap;

use futures_util::future;
use serde_json::json;

use intents_chain::Freshness;
use intents_compiler::IdRange;
use intents_planner::{Account, PlanError};
use intents_registry_client::OrganizationView;
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, Implementation};

use super::clone_error;
use crate::error::ServiceError;
use crate::implementations::{candidate, Candidate};
use crate::registry::{catalog, choose, pick, Document, IndexAccount, IndexKey, IntentReference, VersionChoice};
use crate::requests::planning::BatchedRead;
use crate::Service;

/// One read's documents: the interface, and each implementation that can serve it. A read that
/// names its implementation has one.
pub(super) struct Loaded {
    pub(super) interface: Document,
    pub(super) requested_interface: String,
    pub(super) implementations: Vec<Implementing>,
    pub(super) implementation_named: bool,
}

pub(super) struct Implementing {
    pub(super) document: Document,
    /// How the intent names it: the caller's range, or the exact version that the batch chose.
    pub(super) reference: String,
}

/// One read's version choices, before its documents load.
enum Chosen {
    Named { interface: VersionChoice, implementation: VersionChoice },
    Selecting { interface: VersionChoice, index: IndexAccount },
    Selected { interface: VersionChoice, candidates: Vec<Candidate> },
}

/// The fetched accounts of the batch's document calls, by address.
#[derive(Default)]
struct Fetched(HashMap<Address, Option<Account>>);

impl Fetched {
    /// Fetches each address that no earlier call of the batch fetched, in one call.
    async fn add(
        &mut self,
        service: &Service,
        addresses: impl Iterator<Item = Address>,
        freshness: Freshness,
    ) -> Result<(), ServiceError> {
        let mut missing: Vec<Address> = addresses.filter(|address| !self.0.contains_key(address)).collect();
        missing.sort_unstable_by_key(|address| address.0);
        missing.dedup();

        if missing.is_empty() {
            return Ok(());
        }

        let accounts = service.chain.accounts(&missing, freshness).await?;
        self.0.extend(missing.into_iter().zip(accounts));

        Ok(())
    }

    fn get(&self, address: &Address) -> Option<Account> {
        self.0.get(address).cloned().flatten()
    }
}

/// The documents of every read: the indexes, then the approved implementation indexes of the reads
/// that name no implementation, then the versions and the organizations of those implementations.
pub(super) async fn load(
    service: &Service,
    reads: &[BatchedRead],
) -> Result<Vec<Result<Loaded, ServiceError>>, ServiceError> {
    let references: Vec<Result<IntentKeys, ServiceError>> = reads.iter().map(IntentKeys::parse).collect();
    let mut fetched = Fetched::default();

    let index_addresses = references.iter().flatten().flat_map(IntentKeys::index_addresses);
    fetched.add(service, index_addresses, Freshness::Live).await?;
    let chosen: Vec<Result<Chosen, ServiceError>> =
        references.iter().map(|keys| keys.as_ref().map_err(clone_error)?.choose(&fetched)).collect();

    let approved = chosen.iter().flatten().flat_map(|chosen| match chosen {
        Chosen::Selecting { index, .. } => index.view().map(|view| view.approved().to_vec()).unwrap_or_default(),
        Chosen::Named { .. } | Chosen::Selected { .. } => Vec::new(),
    });
    fetched.add(service, approved.collect::<Vec<_>>().into_iter(), Freshness::Live).await?;
    let chosen: Vec<Result<Chosen, ServiceError>> =
        chosen.into_iter().map(|chosen| chosen.and_then(|chosen| chosen.candidates(&fetched))).collect();

    let versions = chosen.iter().flatten().flat_map(Chosen::document_addresses).collect::<Vec<_>>();
    fetched.add(service, versions.into_iter(), Freshness::Published).await?;

    Ok(references
        .iter()
        .zip(chosen)
        .map(|(keys, chosen)| keys.as_ref().map_err(clone_error)?.loaded(chosen?, &fetched))
        .collect())
}

/// A read's interface and implementation, and their index keys.
struct IntentKeys {
    interface_text: String,
    implementation_text: Option<String>,
    interface: IdRange,
    implementation: Option<IdRange>,
    allow_unapproved: bool,
    interface_key: (IndexKey, Address),
    implementation_key: Option<(IndexKey, Address)>,
}

impl IntentKeys {
    fn parse(read: &BatchedRead) -> Result<Self, ServiceError> {
        let interface = IdRange::parse(&read.interface).map_err(ServiceError::invalid_request)?;
        let implementation = read
            .implementation
            .as_deref()
            .map(|text| IdRange::parse(text).map_err(ServiceError::invalid_request))
            .transpose()?;
        let keyed = |key: IndexKey| key.address().map(|address| (key, address));

        Ok(Self {
            interface_key: keyed(IndexKey::interface(&interface.id))?,
            implementation_key: implementation
                .as_ref()
                .map(|range| keyed(IndexKey::implementation(&range.id)))
                .transpose()?,
            interface_text: read.interface.clone(),
            implementation_text: read.implementation.clone(),
            interface,
            implementation,
            allow_unapproved: read.allow_unapproved,
        })
    }

    fn index_addresses(&self) -> impl Iterator<Item = Address> + '_ {
        core::iter::once(self.interface_key.1).chain(self.implementation_key.as_ref().map(|(_, address)| *address))
    }

    fn choose(&self, fetched: &Fetched) -> Result<Chosen, ServiceError> {
        let index =
            |(key, address): &(IndexKey, Address)| IndexAccount::of(key.clone(), *address, fetched.get(address));
        let interface_index = index(&self.interface_key)?;

        let (Some(range), Some(key)) = (&self.implementation, &self.implementation_key) else {
            let view = interface_index.view()?;
            let interface = VersionChoice::of(&view, &pick(&view, &self.interface, VersionAge::NONE)?.entry)?;

            return Ok(Chosen::Selecting { interface, index: interface_index });
        };

        let reference = IntentReference {
            interface: self.interface.clone(),
            implementation: range.clone(),
            allow_unapproved: self.allow_unapproved,
        };
        let [interface, implementation] = choose(&reference, &interface_index, &index(key)?, VersionAge::NONE)?.choices;

        Ok(Chosen::Named { interface, implementation })
    }

    fn loaded(&self, chosen: Chosen, fetched: &Fetched) -> Result<Loaded, ServiceError> {
        let interface_document = |choice: &VersionChoice| -> Result<Document, ServiceError> {
            Ok(Document {
                organization: self.interface.id.organization.clone(),
                kind: DocumentKind::Interface,
                bytes: choice.document(fetched.get(&choice.address()?))?,
            })
        };

        let (interface, implementations, implementation_named) = match chosen {
            Chosen::Named { interface, implementation } => {
                let document = Document {
                    organization: self
                        .implementation
                        .as_ref()
                        .map(|range| range.id.organization.clone())
                        .unwrap_or_default(),
                    kind: DocumentKind::Implementation,
                    bytes: implementation.document(fetched.get(&implementation.address()?))?,
                };
                let reference = self.implementation_text.clone().unwrap_or_default();

                (interface, vec![Implementing { document, reference }], true)
            }
            Chosen::Selected { interface, candidates } => {
                let implementations = candidates
                    .iter()
                    .map(|candidate| implementing(candidate, fetched))
                    .collect::<Result<Vec<_>, _>>()?;

                (interface, implementations, false)
            }
            Chosen::Selecting { .. } => return Err(PlanError::OutOfOrder.into()),
        };

        Ok(Loaded {
            interface: interface_document(&interface)?,
            requested_interface: self.interface_text.clone(),
            implementations,
            implementation_named,
        })
    }
}

impl Chosen {
    /// The approved implementations of a read that names none.
    fn candidates(self, fetched: &Fetched) -> Result<Self, ServiceError> {
        let Self::Selecting { interface, index } = self else {
            return Ok(self);
        };

        let view = index.view()?;
        let candidates = view
            .approved()
            .iter()
            .filter_map(|address| {
                let account = fetched.get(address)?;
                let owned = account.owner == intents_registry_client::REGISTRY_PROGRAM;

                owned.then(|| candidate(&index.address, &view, *address, &account.data, false)).flatten()
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self::Selected { interface, candidates })
    }

    fn document_addresses(&self) -> Vec<Address> {
        match self {
            Self::Named { interface, implementation } => {
                [interface.address(), implementation.address()].into_iter().flatten().collect()
            }
            Self::Selected { interface, candidates } => interface
                .address()
                .into_iter()
                .chain(candidates.iter().filter_map(|candidate| candidate.choice.address().ok()))
                .chain(candidates.iter().map(|candidate| candidate.choice.organization))
                .collect(),
            Self::Selecting { .. } => Vec::new(),
        }
    }
}

/// A chosen implementation's document, named by its organization's name and its exact version.
fn implementing(candidate: &Candidate, fetched: &Fetched) -> Result<Implementing, ServiceError> {
    let organization = fetched
        .get(&candidate.choice.organization)
        .and_then(|account| OrganizationView::parse(&account.data).ok()?.name().ok().map(str::to_owned))
        .ok_or_else(|| {
            ServiceError::refused(ErrorCode::WrongAccount, "an approved implementation has no organization")
        })?;
    let bytes = candidate.choice.document(fetched.get(&candidate.choice.address()?))?;
    let name = Implementation::parse(&bytes)
        .and_then(|implementation| implementation.name().map(<[u8]>::to_vec))
        .map_err(|error| ServiceError::refused(ErrorCode::WrongDocument, error.to_string()))?;
    let reference = format!("{organization}/{}@{}", String::from_utf8_lossy(&name), candidate.choice.version);

    Ok(Implementing { document: Document { organization, kind: DocumentKind::Implementation, bytes }, reference })
}

/// The intent of one read against one implementation, compiled, with each decimal amount in base units.
async fn compile_intent(
    service: &Service,
    read: &BatchedRead,
    interface: &Document,
    implementation: &Implementing,
) -> Result<Vec<u8>, ServiceError> {
    let catalog = catalog([interface, &implementation.document])?;
    let intent = json!({
        "spec": "intents@1",
        "kind": "intent",
        "interface": &read.interface,
        "implementation": &implementation.reference,
        "inputs": &read.inputs,
    });
    let text = crate::amounts::in_base_units(&service.chain, &catalog, &intent, None).await?.to_string();
    let compiled = catalog.compile_intent(&text).map_err(|report| ServiceError::compile(&report, &text))?;

    Ok(compiled.bytes)
}

pub(super) async fn compile(
    service: &Service,
    read: &BatchedRead,
    loaded: &Result<Loaded, ServiceError>,
) -> Vec<Result<Vec<u8>, ServiceError>> {
    let Ok(loaded) = loaded else {
        return Vec::new();
    };

    future::join_all(
        loaded
            .implementations
            .iter()
            .map(|implementation| compile_intent(service, read, &loaded.interface, implementation)),
    )
    .await
}
