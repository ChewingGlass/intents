//! `GET /v1/organizations/{name}`: what one organization publishes, from the registry listing, and
//! its profile (`profiles`). A deprecated document counts apart, so the retired copies of a moved
//! document do not count as the organization's actions.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use intents_chain::CachedRpc;
use intents_client::json::from_base58;

use crate::listing::RegistryListing;
use crate::profiles::{OrganizationProfiles, Profile};
use crate::{resources, ErrorCode, ServiceError};

pub async fn organization(
    chain: &CachedRpc,
    listing: &RegistryListing,
    profiles: &OrganizationProfiles,
    name: &str,
) -> Result<Value, ServiceError> {
    let registry = resources::registry(chain, listing).await?;
    let unknown = || {
        ServiceError::not_found(ErrorCode::UnknownOrganization, format!("the registry holds no organization `{name}`"))
    };
    let listed = organizations(&registry).find(|organization| organization["name"] == name).ok_or_else(unknown)?;
    let authority = listed["authority"].as_str().and_then(from_base58).ok_or_else(unknown)?;
    let profile = profiles.profile(name, &authority).await;

    serde_json::to_value(summary(&registry, name, profile)).map_err(ServiceError::bad_document)
}

/// What `GET /v1/organizations/{name}` answers.
#[derive(Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OrganizationSummary {
    pub name: String,
    pub address: Option<String>,
    pub authority: Option<String>,
    /// The documents that are not deprecated.
    pub counts: DocumentCounts,
    pub deprecated_counts: DocumentCounts,
    /// The id of each interface that is not deprecated.
    pub interfaces: Vec<String>,
    pub programs: Vec<ProgramSummary>,
    pub restrictions: RestrictionTallies,
    /// The registry's scope defaults hold `org:<name>`, so each new bunker allows it.
    pub in_defaults: bool,
    pub profile: Option<Profile>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DocumentCounts {
    pub interfaces: u32,
    pub implementations: u32,
    pub circuits: u32,
}

/// The live implementations of one program file, by its `programName`.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProgramSummary {
    pub program_name: String,
    pub implementations: u32,
    /// The interfaces that they implement, each once.
    pub interfaces: Vec<String>,
}

/// How many live implementations state no restrictions, state some, restrict by region, need KYC
/// or KYB, or have restrictions that the listing did not read.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RestrictionTallies {
    pub not_stated: u32,
    pub stated: u32,
    pub unread: u32,
    pub geographically_restricted: u32,
    pub requires_kyc: u32,
    pub requires_kyb: u32,
}

fn organizations(registry: &Value) -> impl Iterator<Item = &Value> {
    registry["organizations"].as_array().into_iter().flatten()
}

/// The summary of `name` from the answer of `GET /v1/registry`.
pub fn summary(registry: &Value, name: &str, profile: Option<Profile>) -> OrganizationSummary {
    let of = |key: &str| -> Kinded<'_> {
        let indexes = registry[key].as_array().into_iter().flatten().filter(|index| index["organization"] == name);
        let (live, deprecated) = indexes.partition(|index| index["deprecation"].is_null());

        Kinded { live, deprecated }
    };
    let (interfaces, implementations, circuits) = (of("interfaces"), of("implementations"), of("circuits"));
    let listed = organizations(registry).find(|organization| organization["name"] == name);
    let text = |key: &str| listed.and_then(|organization| organization[key].as_str()).map(str::to_owned);
    let rule = Value::from(format!("org:{name}"));
    let rules = registry.pointer("/scopeDefaults/rules").and_then(Value::as_array);
    let count = |indexes: &[&Value]| u32::try_from(indexes.len()).unwrap_or(u32::MAX);

    OrganizationSummary {
        name: name.to_owned(),
        address: text("address"),
        authority: text("authority"),
        counts: DocumentCounts {
            interfaces: count(&interfaces.live),
            implementations: count(&implementations.live),
            circuits: count(&circuits.live),
        },
        deprecated_counts: DocumentCounts {
            interfaces: count(&interfaces.deprecated),
            implementations: count(&implementations.deprecated),
            circuits: count(&circuits.deprecated),
        },
        interfaces: interfaces.live.iter().filter_map(|index| index["id"].as_str().map(str::to_owned)).collect(),
        programs: programs(&implementations.live),
        restrictions: tallies(&implementations.live),
        in_defaults: rules.is_some_and(|rules| rules.contains(&rule)),
        profile,
    }
}

/// The listed indexes of one kind, split by whether they are deprecated.
struct Kinded<'r> {
    live: Vec<&'r Value>,
    deprecated: Vec<&'r Value>,
}

/// Each program of the live implementations, by its `programName`, with the interfaces that its
/// implementations implement.
fn programs(implementations: &[&Value]) -> Vec<ProgramSummary> {
    let mut programs: BTreeMap<String, ProgramSummary> = BTreeMap::new();
    for implementation in implementations {
        let name = implementation["programName"].as_str().unwrap_or_default().to_owned();
        let program = programs
            .entry(name.clone())
            .or_insert_with(|| ProgramSummary { program_name: name, ..ProgramSummary::default() });
        program.implementations = program.implementations.saturating_add(1);

        let interface = implementation["interface"].as_str();
        if let Some(interface) = interface.filter(|id| !program.interfaces.iter().any(|known| known == id)) {
            program.interfaces.push(interface.to_owned());
        }
    }

    programs.into_values().collect()
}

fn tallies(implementations: &[&Value]) -> RestrictionTallies {
    let restrictions = || implementations.iter().map(|implementation| &implementation["restrictions"]);
    let count = |matching: &dyn Fn(&Value) -> bool| {
        u32::try_from(restrictions().filter(|value| matching(value)).count()).unwrap_or(u32::MAX)
    };
    let answered = |key: &'static str| move |value: &Value| value.is_object() && value[key] == true;

    RestrictionTallies {
        not_stated: count(&|value| *value == "notStated"),
        stated: count(&Value::is_object),
        unread: count(&Value::is_null),
        geographically_restricted: count(&answered("geographicallyRestricted")),
        requires_kyc: count(&answered("requiresKyc")),
        requires_kyb: count(&answered("requiresKyb")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn implementation(id: &str, interface: &str, restrictions: Value, deprecated: bool) -> Value {
        let (organization, name) = id.split_once('/').unwrap();
        let deprecation = if deprecated { json!({ "replacedBy": null, "endOfLife": null }) } else { Value::Null };

        json!({
            "id": id, "organization": organization, "name": name, "interface": interface,
            "programName": name.split('.').next().unwrap(), "restrictions": restrictions, "deprecation": deprecation,
        })
    }

    #[test]
    fn counts_the_live_documents_by_program_and_tallies_their_restrictions() {
        let kamino = json!({ "prohibited": ["US"], "qualifiedOnly": [], "requiresKyc": null, "requiresKyb": null,
                             "geographicallyRestricted": true, "protocolScreens": null });
        let registry = json!({
            "scopeDefaults": { "rules": ["org:solana.org"], "maximumAge": 300 },
            "organizations": [{ "name": "chewing.glass", "address": "A", "authority": "B" }],
            "interfaces": [
                { "id": "chewing.glass/token.transfer", "organization": "chewing.glass", "deprecation": { "replacedBy": "solana.org/token.transfer" } },
                { "id": "chewing.glass/token.launch", "organization": "chewing.glass", "deprecation": null },
            ],
            "implementations": [
                implementation("chewing.glass/kamino.vault.deposit", "solana.org/vault.deposit", kamino.clone(), false),
                implementation("chewing.glass/kamino.vault.withdraw", "solana.org/vault.withdraw", kamino, false),
                implementation("chewing.glass/pumpFun.curve.launch", "chewing.glass/token.launch", json!("notStated"), false),
                implementation("chewing.glass/splToken.transfer", "chewing.glass/token.transfer", json!("notStated"), true),
                implementation("solana.org/splToken.transfer", "solana.org/token.transfer", json!("notStated"), false),
            ],
            "circuits": [],
        });

        let summary = serde_json::to_value(summary(&registry, "chewing.glass", None)).unwrap();

        assert_eq!(summary["counts"], json!({ "interfaces": 1, "implementations": 3, "circuits": 0 }));
        assert_eq!(summary["deprecatedCounts"], json!({ "interfaces": 1, "implementations": 1, "circuits": 0 }));
        assert_eq!(summary["interfaces"], json!(["chewing.glass/token.launch"]));
        assert_eq!(
            summary["programs"],
            json!([
                { "programName": "kamino", "implementations": 2, "interfaces": ["solana.org/vault.deposit", "solana.org/vault.withdraw"] },
                { "programName": "pumpFun", "implementations": 1, "interfaces": ["chewing.glass/token.launch"] },
            ])
        );
        assert_eq!(
            summary["restrictions"],
            json!({ "notStated": 1, "stated": 2, "unread": 0, "geographicallyRestricted": 2, "requiresKyc": 0, "requiresKyb": 0 })
        );
        assert_eq!((summary["inDefaults"].clone(), summary["authority"].clone()), (json!(false), json!("B")));
        assert!(super::summary(&registry, "solana.org", None).in_defaults);
    }
}
