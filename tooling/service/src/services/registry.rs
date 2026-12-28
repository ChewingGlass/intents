//! Reads the registry through the cache. Indexes are live reads under a subscription. Version
//! accounts are published copies, because a version never changes while it exists, and the live
//! index that lists it is read first.

use crate::ErrorCode;
use intents_chain::{CachedRpc, Freshness};
use intents_compiler::diagnostic::Report;
use intents_compiler::{Catalog, Id, IdRange};
use intents_planner::{
    governing_minimum, resolve_caret, Account, AccountMap, HeldBack, MinimumAge, Resolved, ScopeRead, SlotTime,
    Unresolved, VersionAge, CLOCK_SYSVAR,
};
use intents_registry_client::{
    index_address, name_hash, organization_address, version_address, IndexView, VersionEntry, CIRCUIT_DISCRIMINATOR,
    IMPLEMENTATION_DISCRIMINATOR, INTERFACE_DISCRIMINATOR, REGISTRY_PROGRAM, VERSION_DOCUMENT_OFFSET,
};
use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::{Address, Implementation, IntentVersions, Interface};
use serde::Serialize;
use serde_json::json;

use crate::error::ServiceError;

/// One interface or implementation, by its id.
#[derive(Clone, Debug)]
pub struct IndexKey {
    pub kind: DocumentKind,
    pub id: Id,
}

/// An index account that the registry owns.
pub struct IndexAccount {
    pub key: IndexKey,
    pub address: Address,
    pub data: Vec<u8>,
}

/// A version account to read.
#[derive(Clone)]
pub struct VersionChoice {
    pub kind: DocumentKind,
    pub organization: Address,
    pub name_hash: [u8; 32],
    pub version: SemverV1,
}

/// A published document, with the name of its organization.
#[derive(Clone, Debug)]
pub struct Document {
    pub organization: String,
    pub kind: DocumentKind,
    pub bytes: Vec<u8>,
}

/// What one intent of a request names.
pub struct IntentReference {
    pub interface: IdRange,
    pub implementation: IdRange,
    pub allow_unapproved: bool,
}

/// The two documents of one intent, and each newer version that the minimum version age holds back.
pub struct IntentDocuments {
    pub interface: Document,
    pub implementation: Document,
    pub held_back: Vec<HeldBackVersion>,
}

/// A newer version of a document that the wallet's minimum version age holds back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HeldBackVersion {
    /// The document's id, such as `solana.org/token.transfer`.
    pub document: String,
    /// The version that the plan uses, or `None` when no version is old enough.
    pub used: Option<String>,
    pub newer: String,
    pub seconds_left: u64,
    pub minimum_seconds: u64,
}

/// The minimum ages of the wallet's scope, and the cluster's slot time that estimates the wait of a
/// builder deploy in seconds. A version waits in exact seconds.
#[derive(Clone, Copy, Debug)]
pub struct WalletAge {
    pub age: VersionAge,
    pub slot_time: Option<SlotTime>,
}

impl WalletAge {
    pub const NONE: Self = Self { age: VersionAge::NONE, slot_time: None };
}

impl HeldBackVersion {
    fn of(id: &Id, used: Option<&VersionEntry>, held: HeldBack, wallet: WalletAge) -> Self {
        Self {
            document: id.to_string(),
            used: used.map(|entry| entry.version.to_string()),
            newer: held.version.to_string(),
            seconds_left: held.seconds_left,
            minimum_seconds: wallet.age.minimum.version_seconds,
        }
    }

    /// The refusal of a plan that no version of the document is old enough for.
    fn refusal(self) -> ServiceError {
        let message = format!(
            "{}@{} is too new for the wallet's minimum version age, and no older version is in the range. It is old enough in {} seconds.",
            self.document, self.newer, self.seconds_left
        );

        ServiceError {
            details: json!({ "heldBack": self }),
            ..ServiceError::refused(ErrorCode::VersionTooNew, message)
        }
    }
}

pub struct Registry<'s> {
    pub chain: &'s CachedRpc,
}

impl IndexKey {
    pub fn interface(id: &Id) -> Self {
        Self { kind: DocumentKind::Interface, id: id.clone() }
    }

    pub fn implementation(id: &Id) -> Self {
        Self { kind: DocumentKind::Implementation, id: id.clone() }
    }

    pub fn circuit(id: &Id) -> Self {
        Self { kind: DocumentKind::Circuit, id: id.clone() }
    }

    pub fn organization(&self) -> Result<Address, ServiceError> {
        organization_address(&self.id.organization).map_err(|error| ServiceError::invalid_request(error.to_string()))
    }

    pub fn address(&self) -> Result<Address, ServiceError> {
        index_address(self.kind, &self.organization()?, &name_hash(&self.id.name))
            .map_err(|error| ServiceError::invalid_request(error.to_string()))
    }

    fn kind_text(&self) -> &'static str {
        match self.kind {
            DocumentKind::Interface => "interface",
            DocumentKind::Circuit => "circuit",
            DocumentKind::Implementation
            | DocumentKind::Intent
            | DocumentKind::GuardConfig
            | DocumentKind::GuardCounter => "implementation",
        }
    }
}

impl IndexAccount {
    /// The index that `key` names, from its account, which the registry must own.
    pub fn of(key: IndexKey, address: Address, account: Option<Account>) -> Result<Self, ServiceError> {
        let Some(account) = account.filter(|account| account.owner == REGISTRY_PROGRAM) else {
            let code = if key.kind == DocumentKind::Interface {
                ErrorCode::UnknownInterface
            } else {
                ErrorCode::UnknownImplementation
            };

            return Err(ServiceError::not_found(
                code,
                format!("the registry holds no {} `{}`", key.kind_text(), key.id),
            ));
        };

        Ok(Self { key, address, data: account.data })
    }

    pub fn view(&self) -> Result<IndexView<'_>, ServiceError> {
        IndexView::parse(&self.data).map_err(|error| ServiceError::refused(ErrorCode::WrongAccount, error.to_string()))
    }
}

impl VersionChoice {
    pub fn of(index: &IndexView<'_>, entry: &VersionEntry) -> Result<Self, ServiceError> {
        let kind = index.kind().map_err(|error| ServiceError::refused(ErrorCode::WrongAccount, error.to_string()))?;

        Ok(Self { kind, organization: *index.organization(), name_hash: *index.name_hash(), version: entry.version })
    }

    pub fn address(&self) -> Result<Address, ServiceError> {
        version_address(self.kind, &self.organization, &self.name_hash, &self.version)
            .map_err(|error| ServiceError::invalid_request(error.to_string()))
    }

    /// The index that lists this version.
    pub fn index_address(&self) -> Result<Address, ServiceError> {
        index_address(self.kind, &self.organization, &self.name_hash)
            .map_err(|error| ServiceError::invalid_request(error.to_string()))
    }

    /// The document of the version account, which the registry must own.
    pub fn document(&self, account: Option<Account>) -> Result<Vec<u8>, ServiceError> {
        let discriminator = match self.kind {
            DocumentKind::Interface => INTERFACE_DISCRIMINATOR,
            DocumentKind::Circuit => CIRCUIT_DISCRIMINATOR,
            DocumentKind::Implementation
            | DocumentKind::Intent
            | DocumentKind::GuardConfig
            | DocumentKind::GuardCounter => IMPLEMENTATION_DISCRIMINATOR,
        };

        account
            .filter(|account| account.owner == REGISTRY_PROGRAM && account.data.starts_with(&discriminator))
            .and_then(|account| account.data.get(VERSION_DOCUMENT_OFFSET..).map(<[u8]>::to_vec))
            .ok_or_else(|| {
                ServiceError::not_found(
                    ErrorCode::NoDocument,
                    format!("the registry holds no document at version {}", self.version),
                )
            })
    }
}

/// The document in the registry's version account at `address`. An intent does not name its documents,
/// so the document's own id must derive `address`.
pub fn version_document(
    kind: DocumentKind,
    address: &Address,
    account: Option<Account>,
) -> Result<Vec<u8>, ServiceError> {
    let unknown =
        || ServiceError::not_found(ErrorCode::NoDocument, format!("the registry holds no document at {address:?}"));
    let discriminator = match kind {
        DocumentKind::Interface => INTERFACE_DISCRIMINATOR,
        DocumentKind::Circuit => CIRCUIT_DISCRIMINATOR,
        DocumentKind::Implementation
        | DocumentKind::Intent
        | DocumentKind::GuardConfig
        | DocumentKind::GuardCounter => IMPLEMENTATION_DISCRIMINATOR,
    };
    let document = account
        .filter(|account| account.owner == REGISTRY_PROGRAM && account.data.starts_with(&discriminator))
        .and_then(|account| account.data.get(VERSION_DOCUMENT_OFFSET..).map(<[u8]>::to_vec))
        .ok_or_else(unknown)?;
    let id = match kind {
        DocumentKind::Interface => Interface::parse_published(&document).map(|interface| *interface.id()),
        DocumentKind::Implementation => {
            Implementation::parse_published(&document).map(|implementation| *implementation.id())
        }
        DocumentKind::Intent | DocumentKind::GuardConfig | DocumentKind::GuardCounter | DocumentKind::Circuit => {
            Err(intents_spec::SpecError::WrongKind)
        }
    };
    let id = id.map_err(ServiceError::bad_document)?;
    let at_its_address =
        version_address(kind, &id.publisher, &id.name_hash, &id.version).is_ok_and(|derived| derived == *address);

    match at_its_address {
        true => Ok(document),
        false => Err(unknown()),
    }
}

/// The two documents of each of `versions`, in one call.
pub async fn intent_documents_at(
    chain: &CachedRpc,
    versions: &[IntentVersions],
) -> Result<Vec<[Vec<u8>; 2]>, ServiceError> {
    let addresses: Vec<Address> =
        versions.iter().flat_map(|versions| [versions.interface, versions.implementation]).collect();
    let accounts = chain.accounts(&addresses, Freshness::Published).await?;
    let documents = accounts.as_chunks::<2>().0.iter().zip(versions).map(|([interface, implementation], versions)| {
        Ok([
            version_document(DocumentKind::Interface, &versions.interface, interface.clone())?,
            version_document(DocumentKind::Implementation, &versions.implementation, implementation.clone())?,
        ])
    });

    documents.collect()
}

impl Registry<'_> {
    /// Each index, in one call. The start-up read follows each index that the registry lists, so a
    /// request never adds a subscription, even for an id that names no index.
    pub async fn indexes(&self, keys: Vec<IndexKey>) -> Result<Vec<IndexAccount>, ServiceError> {
        let addresses = keys.iter().map(IndexKey::address).collect::<Result<Vec<_>, _>>()?;
        let accounts = self.chain.accounts(&addresses, Freshness::Live).await?;

        keys.into_iter()
            .zip(addresses)
            .zip(accounts)
            .map(|((key, address), account)| IndexAccount::of(key, address, account))
            .collect()
    }

    /// The minimum ages of the scope that governs `principal`, at the chain's clock. A minimum
    /// builder age also reads the cluster's slot time.
    pub async fn version_age(&self, principal: &Address) -> Result<WalletAge, ServiceError> {
        let mut accounts = AccountMap::default();
        loop {
            match governing_minimum(&accounts, principal)? {
                ScopeRead::Fetch(addresses) => {
                    accounts.insert_fetched(&addresses, self.chain.accounts(&addresses, Freshness::Live).await?)
                }
                ScopeRead::Minimum(MinimumAge::NONE) => return Ok(WalletAge::NONE),
                ScopeRead::Minimum(minimum) => {
                    let clock = self.chain.account(&CLOCK_SYSVAR, Freshness::Live).await?.unwrap_or_default();
                    let age = VersionAge::at(minimum, &clock.data)?;
                    let slot_time = match minimum.builder_slots {
                        0 => None,
                        _ => Some(self.chain.slot_time().await?),
                    };

                    return Ok(WalletAge { age, slot_time });
                }
            }
        }
    }

    /// The document of each version, in one call.
    pub async fn documents(&self, versions: &[VersionChoice]) -> Result<Vec<Vec<u8>>, ServiceError> {
        let addresses = versions.iter().map(VersionChoice::address).collect::<Result<Vec<_>, _>>()?;
        let accounts = self.chain.accounts(&addresses, Freshness::Published).await?;

        versions.iter().zip(accounts).map(|(choice, account)| choice.document(account)).collect()
    }

    /// The documents of each intent under `age`: one call for the indexes, then one for the versions.
    pub async fn intent_documents(
        &self,
        references: &[IntentReference],
        wallet: WalletAge,
    ) -> Result<Vec<IntentDocuments>, ServiceError> {
        let keys = references
            .iter()
            .flat_map(|reference| {
                [IndexKey::interface(&reference.interface.id), IndexKey::implementation(&reference.implementation.id)]
            })
            .collect();
        let indexes = self.indexes(keys).await?;

        let chosen = references
            .iter()
            .zip(indexes.as_chunks::<2>().0)
            .map(|(reference, [interface, implementation])| choose(reference, interface, implementation, wallet))
            .collect::<Result<Vec<_>, _>>()?;
        let choices: Vec<VersionChoice> = chosen.iter().flat_map(|chosen| chosen.choices.clone()).collect();

        let documents = self.documents(&choices).await?;
        let document = |organization: &Id, kind, bytes: &Vec<u8>| Document {
            organization: organization.organization.clone(),
            kind,
            bytes: bytes.clone(),
        };

        Ok(references
            .iter()
            .zip(documents.as_chunks::<2>().0)
            .zip(chosen)
            .map(|((reference, [interface, implementation]), chosen)| IntentDocuments {
                interface: document(&reference.interface.id, DocumentKind::Interface, interface),
                implementation: document(&reference.implementation.id, DocumentKind::Implementation, implementation),
                held_back: chosen.held_back,
            })
            .collect())
    }
}

/// The versions of one intent, and each newer version that the minimum version age holds back.
pub struct ChosenVersions {
    pub choices: [VersionChoice; 2],
    pub held_back: Vec<HeldBackVersion>,
}

/// The versions of one intent under `age`. The implementation must be approved, unless the intent
/// allows it.
pub fn choose(
    reference: &IntentReference,
    interface: &IndexAccount,
    implementation: &IndexAccount,
    wallet: WalletAge,
) -> Result<ChosenVersions, ServiceError> {
    let interface_view = interface.view()?;
    let implementation_view = implementation.view()?;
    let interface_pick = pick(&interface_view, &reference.interface, wallet)?;
    let implementation_pick = pick(&implementation_view, &reference.implementation, wallet)?;
    let implementation_entry = implementation_pick.entry;
    let approved = interface_view.approves(&implementation.address) && implementation_entry.approved;

    if !approved && !reference.allow_unapproved {
        return Err(ServiceError::refused(
            ErrorCode::NotApproved,
            format!(
                "{}@{} is not approved for {}. Set `options.allowUnapproved` to use it.",
                implementation.key.id, implementation_entry.version, interface.key.id,
            ),
        ));
    }

    let held_back = [(&reference.interface.id, interface_pick), (&reference.implementation.id, implementation_pick)]
        .into_iter()
        .filter_map(|(id, picked)| Some(HeldBackVersion::of(id, Some(&picked.entry), picked.held_back?, wallet)))
        .collect();

    Ok(ChosenVersions {
        choices: [
            VersionChoice::of(&interface_view, &interface_pick.entry)?,
            VersionChoice::of(&implementation_view, &implementation_entry)?,
        ],
        held_back,
    })
}

/// The version that `range` resolves to under `age`. A caret range resolves as the registry resolves
/// it ([`resolve_caret`]). An exact version can be above the head, so that a publisher can test it
/// before `set_head`, and it must be old enough. A paused document plans no version, because
/// `execute` refuses it.
pub fn pick(index: &IndexView<'_>, range: &IdRange, wallet: WalletAge) -> Result<Resolved, ServiceError> {
    let age = wallet.age;
    if index.paused() {
        return Err(ServiceError::refused(
            ErrorCode::Paused,
            format!("{} is paused by the registry's definition pause authority, so no intent of it runs", range.id),
        ));
    }

    let no_version =
        || ServiceError::refused(ErrorCode::NoVersion, format!("no released version of {} is in the range", range.id));
    if !range.exact {
        return resolve_caret(index, range.lowest, age).map_err(|unresolved| match unresolved {
            Unresolved::NoVersion => no_version(),
            Unresolved::TooNew(held) => HeldBackVersion::of(&range.id, None, held, wallet).refusal(),
        });
    }

    let entry = index.entry(&range.lowest).ok_or_else(no_version)?;
    if entry.removed {
        return Err(ServiceError::refused(ErrorCode::Removed, format!("{}@{} was removed", range.id, range.lowest)));
    }

    match age.seconds_left(entry.released_at) {
        0 => Ok(Resolved { entry, held_back: None }),
        seconds_left => {
            let held = HeldBack { version: entry.version, seconds_left };

            Err(HeldBackVersion::of(&range.id, None, held, wallet).refusal())
        }
    }
}

/// The highest released version, for a caller that names no range.
pub fn released(index: &IndexView<'_>) -> Option<VersionEntry> {
    let head = index.head()?;

    index.versions().filter(|entry| !entry.removed && entry.version <= head).last()
}

/// A catalog of `documents`, with the address of each organization that publishes one.
pub fn catalog<'d>(documents: impl IntoIterator<Item = &'d Document> + Clone) -> Result<Catalog, ServiceError> {
    let mut catalog = documents.clone().into_iter().try_fold(Catalog::default(), |catalog, document| {
        let address = organization_address(&document.organization)
            .map_err(|error| ServiceError::invalid_request(error.to_string()))?;

        Ok::<_, ServiceError>(catalog.with_publisher(&document.organization, address))
    })?;

    for document in documents {
        let inserted = match document.kind {
            DocumentKind::Interface => {
                catalog.insert_interface(&document.organization, document.bytes.clone()).map(|_| ())
            }
            DocumentKind::Implementation => {
                catalog.insert_implementation(&document.organization, document.bytes.clone()).map(|_| ())
            }
            DocumentKind::Intent | DocumentKind::GuardConfig | DocumentKind::GuardCounter | DocumentKind::Circuit => {
                return Err(ServiceError::refused(
                    ErrorCode::WrongDocument,
                    "a catalog holds interfaces and implementations only",
                ))
            }
        };

        inserted.map_err(|error| ServiceError::refused(ErrorCode::WrongDocument, error.to_string()))?;
    }

    Ok(catalog)
}

/// The first finding of a report, for a short reason.
pub fn first_finding(report: &Report) -> String {
    report
        .diagnostics
        .first()
        .map(|finding| finding.message.clone())
        .unwrap_or_else(|| "the intent does not compile".to_owned())
}

#[cfg(test)]
mod tests {
    use intents_registry_client::INDEX_DISCRIMINATOR;
    use intents_spec::wire::PodU16;

    use super::*;

    fn semver(major: u16, minor: u16, patch: u16) -> SemverV1 {
        SemverV1 { major: PodU16::new(major), minor: PodU16::new(minor), patch: PodU16::new(patch) }
    }

    /// An index account, in the layout that the registry writes: the fixed part, then one 25-byte
    /// entry for each version, oldest first. Each version is `(version, removed)`.
    fn index(head: Option<SemverV1>, versions: &[(SemverV1, bool)]) -> Vec<u8> {
        let semver_bytes = |version: SemverV1| [version.major.0, version.minor.0, version.patch.0].concat();
        let entries: Vec<u8> = versions
            .iter()
            .flat_map(|(version, removed)| {
                let slot = 7u64.to_le_bytes().to_vec();
                [semver_bytes(*version), slot.clone(), vec![1, u8::from(*removed), 1], slot].concat()
            })
            .collect();
        let fixed = [
            &INDEX_DISCRIMINATOR[..],
            &[u8::from(DocumentKind::Interface)],
            &[0; 32 * 5],
            &[0, u8::from(head.is_some())],
            &semver_bytes(head.unwrap_or(semver(0, 0, 0))),
            &u32::try_from(versions.len()).unwrap().to_le_bytes(),
            &[0; 1 + 32 + 8 + 1],
            &u32::try_from(entries.len()).unwrap().to_le_bytes(),
        ]
        .concat();

        [fixed, entries].concat()
    }

    fn resolve(data: &[u8], range: &str) -> Result<String, ErrorCode> {
        let range = IdRange::parse(&format!("solana.org/token.transfer@{range}")).unwrap();

        pick(&IndexView::parse(data).unwrap(), &range, WalletAge::NONE)
            .map(|resolved| resolved.entry.version.to_string())
            .map_err(|error| error.code)
    }

    #[test]
    fn a_range_resolves_to_the_highest_version_up_to_the_head() {
        let data = index(
            Some(semver(1, 1, 0)),
            &[(semver(1, 0, 0), false), (semver(1, 1, 0), false), (semver(1, 2, 0), false)],
        );

        assert_eq!(resolve(&data, "^1"), Ok("1.1.0".to_owned()));
        assert_eq!(resolve(&data, "^1.2"), Err(ErrorCode::NoVersion));
        assert_eq!(resolve(&data, "1.2.0"), Ok("1.2.0".to_owned()));
    }

    #[test]
    fn a_range_skips_a_removed_version_and_an_exact_version_refuses_it() {
        let data = index(
            Some(semver(1, 1, 0)),
            &[(semver(1, 0, 0), false), (semver(1, 0, 1), true), (semver(1, 1, 0), false)],
        );

        assert_eq!(resolve(&data, "^1.0.1"), Ok("1.1.0".to_owned()));
        assert_eq!(resolve(&data, "1.0.1"), Err(ErrorCode::Removed));
    }

    #[test]
    fn an_index_with_no_head_releases_nothing() {
        let data = index(None, &[(semver(1, 0, 0), false)]);

        assert_eq!(resolve(&data, "^1"), Err(ErrorCode::NoVersion));
        assert_eq!(resolve(&data, "1.0.0"), Ok("1.0.0".to_owned()));
        assert!(released(&IndexView::parse(&data).unwrap()).is_none());
    }

    /// The release time of the second entry: the entries start at 227, and an entry of 25 bytes holds
    /// its release time at 17.
    const SECOND_RELEASED_AT: core::ops::Range<usize> = 269..277;

    fn second_released_at(mut data: Vec<u8>, unix_time: u64) -> Vec<u8> {
        data[SECOND_RELEASED_AT].copy_from_slice(&unix_time.to_le_bytes());

        data
    }

    /// A minimum of 100 seconds at the unix time 550.
    fn waiting_wallet() -> WalletAge {
        let minimum = MinimumAge { version_seconds: 100, builder_slots: 0 };

        WalletAge { age: VersionAge { minimum, now: 550, now_slot: 0 }, slot_time: None }
    }

    #[test]
    fn a_range_holds_back_a_version_that_is_too_new() {
        let versions = [(semver(1, 0, 0), false), (semver(1, 1, 0), false)];
        let data = second_released_at(index(Some(semver(1, 1, 0)), &versions), 500);
        let age = waiting_wallet();
        let range = |text: &str| IdRange::parse(&format!("solana.org/token.transfer@{text}")).unwrap();
        let view = IndexView::parse(&data).unwrap();

        let resolved = pick(&view, &range("^1"), age).unwrap();
        assert_eq!(resolved.entry.version, semver(1, 0, 0));
        assert_eq!(resolved.held_back, Some(HeldBack { version: semver(1, 1, 0), seconds_left: 50 }));

        let refused = pick(&view, &range("1.1.0"), age).err().unwrap();
        assert_eq!(refused.code, ErrorCode::VersionTooNew);
        assert_eq!(refused.details["heldBack"]["newer"], "1.1.0");
        assert_eq!(refused.details["heldBack"]["secondsLeft"], 50);
    }

    #[test]
    fn the_chosen_versions_name_each_document_that_waits() {
        let account = |kind, data: Vec<u8>| {
            let id = Id::parse("solana.org/token.transfer").unwrap();

            IndexAccount { key: IndexKey { kind, id }, address: Address([3; 32]), data }
        };
        let versions = [(semver(1, 0, 0), false), (semver(1, 1, 0), false)];
        let interface =
            account(DocumentKind::Interface, second_released_at(index(Some(semver(1, 1, 0)), &versions), 500));
        let reference = IntentReference {
            interface: IdRange::parse("solana.org/token.transfer@^1").unwrap(),
            implementation: IdRange::parse("solana.org/token.transfer@^1").unwrap(),
            allow_unapproved: true,
        };
        let age = waiting_wallet();

        let chosen = choose(&reference, &interface, &interface, age).unwrap();
        let waiting = HeldBackVersion {
            document: "solana.org/token.transfer".to_owned(),
            used: Some("1.0.0".to_owned()),
            newer: "1.1.0".to_owned(),
            seconds_left: 50,
            minimum_seconds: 100,
        };

        assert_eq!(chosen.held_back, [waiting.clone(), waiting]);
    }

    /// The paused flag is the last byte of the header. A paused index plans no version.
    #[test]
    fn a_paused_index_plans_no_version() {
        let mut data = index(Some(semver(1, 0, 0)), &[(semver(1, 0, 0), false)]);
        let paused_at = INDEX_DISCRIMINATOR.len() + 214;
        data[paused_at] = 1;

        assert!(IndexView::parse(&data).unwrap().paused());
        assert_eq!(resolve(&data, "^1"), Err(ErrorCode::Paused));
        assert_eq!(resolve(&data, "1.0.0"), Err(ErrorCode::Paused));
    }
}
