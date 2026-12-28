//! An organization's profile: its own name for itself, a description, a URL, and a display name
//! for each of its programs. Nothing onchain holds it, so a client shows it as the organization's
//! own words (`DESIGN.md`, 4.24).
//!
//! The profile is the optional JSON at `https://<organization>/.well-known/intents-organization.json`.
//! It is `confirmed` only when its `authority` is the organization's authority onchain. The service
//! config can state a profile in place of the fetch, such as on devnet, where the service does not
//! host the domain. Such a profile comes from the service, not from the organization.
//!
//! An organization name is not checked onchain, so the fetch treats it as untrusted. It fetches only
//! a plain public DNS name, never an IP literal or a local name, and the transport connects only to
//! public addresses, follows no redirect, and reads at most [`MAX_PROFILE_BYTES`]. A failed fetch is
//! no error: the profile is absent.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use intents_client::json::{base58, from_base58};
use intents_client::remote::PublicDocuments;
use intents_spec::Address;

/// The largest profile that the service reads.
pub const MAX_PROFILE_BYTES: usize = 16 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a fetched profile, or the absence of one, serves before the next fetch.
const FOUND_FOR: Duration = Duration::from_secs(10 * 60);
const ABSENT_FOR: Duration = Duration::from_secs(2 * 60);
/// The most organizations that the cache holds. A full cache forgets every entry.
const MAX_CACHED: usize = 512;
const MAX_TEXT: usize = 280;
const MAX_PROGRAMS: usize = 64;
const WELL_KNOWN: &str = "/.well-known/intents-organization.json";

/// The profile document, as an organization or the service config states it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ProfileDocument {
    pub name: String,
    pub description: Option<String>,
    pub url: Option<String>,
    pub authority: Option<String>,
    #[serde(default)]
    pub programs: HashMap<String, String>,
}

/// Who states a profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ProfileSource {
    /// The organization's well-known file.
    Organization,
    /// The service config, in place of the fetch.
    Service,
}

/// A profile as `GET /v1/organizations/{name}` answers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub source: ProfileSource,
    /// The profile's `authority` is the organization's authority onchain.
    pub confirmed: bool,
    pub name: String,
    pub description: Option<String>,
    pub url: Option<String>,
    pub authority: Option<String>,
    /// The display name of each program, by the `programName` of its program file.
    pub programs: std::collections::BTreeMap<String, String>,
}

struct Cached {
    at: Instant,
    document: Option<ProfileDocument>,
}

/// The profiles that the service config states, and a cache of the fetched ones.
pub struct OrganizationProfiles {
    stated: HashMap<String, ProfileDocument>,
    documents: Option<PublicDocuments>,
    cache: Mutex<HashMap<String, Cached>>,
}

impl OrganizationProfiles {
    /// `stated` takes the place of the fetch for its organizations. Without `fetch`, the service
    /// fetches nothing, as in a test.
    pub fn new(stated: HashMap<String, ProfileDocument>, fetch: bool) -> Result<Self, String> {
        let documents = fetch
            .then(|| PublicDocuments::new(FETCH_TIMEOUT, MAX_PROFILE_BYTES))
            .transpose()
            .map_err(|e| e.to_string())?;

        Ok(Self { stated, documents, cache: Mutex::new(HashMap::new()) })
    }

    /// The profile of `organization`, whose authority onchain is `authority`, or `None`.
    pub async fn profile(&self, organization: &str, authority: &Address) -> Option<Profile> {
        if let Some(stated) = self.stated.get(organization) {
            return checked(stated.clone()).map(|document| profile(document, ProfileSource::Service, authority));
        }

        let document = match self.cached(organization) {
            Some(cached) => cached,
            None => {
                let fetched = self.fetch(organization).await;
                self.remember(organization, fetched.clone());
                fetched
            }
        };

        document.map(|document| profile(document, ProfileSource::Organization, authority))
    }

    fn cached(&self, organization: &str) -> Option<Option<ProfileDocument>> {
        let cache = self.cache.lock().ok()?;
        let entry = cache.get(organization)?;
        let lasts = if entry.document.is_some() { FOUND_FOR } else { ABSENT_FOR };

        (entry.at.elapsed() < lasts).then(|| entry.document.clone())
    }

    fn remember(&self, organization: &str, document: Option<ProfileDocument>) {
        let Ok(mut cache) = self.cache.lock() else { return };
        if cache.len() >= MAX_CACHED {
            cache.clear();
        }

        cache.insert(organization.to_owned(), Cached { at: Instant::now(), document });
    }

    async fn fetch(&self, organization: &str) -> Option<ProfileDocument> {
        let documents = self.documents.as_ref()?;
        let host = public_host(organization)?;
        let answer = documents.get_json(&format!("https://{host}{WELL_KNOWN}")).await.ok()?;

        checked(serde_json::from_value(answer).ok()?)
    }
}

fn profile(document: ProfileDocument, source: ProfileSource, authority: &Address) -> Profile {
    let confirmed = document.authority.as_deref().and_then(from_base58).is_some_and(|stated| stated == *authority);

    Profile {
        source,
        confirmed,
        name: document.name,
        description: document.description,
        url: document.url,
        authority: document.authority.map(|text| from_base58(&text).map_or(text, |address| base58(&address))),
        programs: document.programs.into_iter().collect(),
    }
}

/// The document when each text is short and printable, the URL is HTTPS, and the authority is an
/// address.
fn checked(document: ProfileDocument) -> Option<ProfileDocument> {
    let text = |value: &str| value.len() <= MAX_TEXT && !value.is_empty() && !value.chars().any(char::is_control);
    let optional = |value: &Option<String>| value.as_deref().is_none_or(text);
    let https = document.url.as_deref().is_none_or(|url| url.starts_with("https://") && text(url));
    let authority = document.authority.as_deref().is_none_or(|address| from_base58(address).is_some());
    let programs = document.programs.len() <= MAX_PROGRAMS
        && document.programs.iter().all(|(name, shown)| text(name) && text(shown));

    (text(&document.name) && optional(&document.description) && https && authority && programs).then_some(document)
}

/// `name` when it is a plain public DNS name: two labels or more of lowercase letters, digits and
/// inner hyphens, a top label that is not all digits, and no local or reserved suffix. So an IP
/// literal and `localhost` are never fetched.
pub fn public_host(name: &str) -> Option<&str> {
    const LOCAL: [&str; 8] = ["localhost", "local", "internal", "lan", "home", "arpa", "onion", "test"];

    let label = |part: &str| {
        (1..=63).contains(&part.len())
            && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && !part.starts_with('-')
            && !part.ends_with('-')
    };
    let labels: Vec<&str> = name.split('.').collect();
    let top = labels.last().copied().unwrap_or_default();
    let plain = name.len() <= 253 && labels.len() >= 2 && labels.iter().all(|part| label(part));

    (plain && !top.chars().all(|c| c.is_ascii_digit()) && !LOCAL.contains(&top)).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTHORITY: Address = Address([7; 32]);

    fn document(authority: Option<Address>) -> ProfileDocument {
        ProfileDocument {
            name: "Solana Foundation".into(),
            description: Some("Core Solana definitions.".into()),
            url: Some("https://solana.org".into()),
            authority: authority.map(|address| base58(&address)),
            programs: HashMap::from([("splToken".to_owned(), "SPL Token".to_owned())]),
        }
    }

    #[test]
    fn fetches_only_a_plain_public_dns_name() {
        for name in ["solana.org", "chewing.glass", "ore.com", "a-b.example.co"] {
            assert_eq!(public_host(name), Some(name), "{name}");
        }

        for name in [
            "localhost",
            "intents.localhost",
            "127.0.0.1",
            "10.0.0.1",
            "[::1]",
            "::1",
            "solana",
            "Solana.org",
            "solana.org.",
            "-a.org",
            "a_b.org",
            "a..org",
            "printer.local",
            "metadata.google.internal",
            "1.2.3.4.in-addr.arpa",
            "solana.org/path",
            "solana.org:8443",
            "user@solana.org",
        ] {
            assert_eq!(public_host(name), None, "{name}");
        }
    }

    #[tokio::test]
    async fn a_stated_profile_comes_from_the_service_and_is_confirmed_by_its_authority() {
        let profiles = OrganizationProfiles::new(
            HashMap::from([
                ("solana.org".to_owned(), document(Some(AUTHORITY))),
                ("chewing.glass".to_owned(), document(Some(Address([8; 32])))),
            ]),
            false,
        )
        .unwrap();

        let solana = profiles.profile("solana.org", &AUTHORITY).await.unwrap();
        assert_eq!((solana.source, solana.confirmed), (ProfileSource::Service, true));
        assert_eq!(solana.programs.get("splToken").map(String::as_str), Some("SPL Token"));
        assert!(!profiles.profile("chewing.glass", &AUTHORITY).await.unwrap().confirmed);
        assert_eq!(profiles.profile("ore.com", &AUTHORITY).await, None);
    }

    /// The devnet service states these profiles, so each must pass the checks of a fetched one.
    #[test]
    fn the_devnet_profiles_read_and_pass_the_checks() {
        let text = include_str!("../../../../devnet/organization-profiles.json");
        let stated: HashMap<String, ProfileDocument> = serde_json::from_str(text).unwrap();

        assert_eq!(stated.len(), 2);
        assert!(stated.values().all(|document| checked(document.clone()).is_some()));
    }

    #[test]
    fn refuses_a_profile_with_a_long_or_unprintable_text_or_a_url_that_is_not_https() {
        let with = |edit: fn(&mut ProfileDocument)| {
            let mut changed = document(None);
            edit(&mut changed);
            checked(changed)
        };

        assert!(checked(document(None)).is_some());
        assert!(with(|document| document.name = "a".repeat(MAX_TEXT + 1)).is_none());
        assert!(with(|document| document.description = Some("line\u{7}".into())).is_none());
        assert!(with(|document| document.url = Some("http://solana.org".into())).is_none());
        assert!(with(|document| document.authority = Some("not an address".into())).is_none());
    }
}
