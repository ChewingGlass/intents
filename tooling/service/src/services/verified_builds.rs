//! The verified-build status of a builder program, from the OtterSec verification API
//! (`GET <base>/status/<program>`, `tooling/service/README.md`, "Builder programs and verified builds").
//!
//! The API is not trusted. A status is `verified` only when the API's hashes equal the executable
//! hash that the service computed from the chain. A failed, slow or malformed answer is `notChecked`,
//! never `unverified`. The base is a fixed public HTTPS host from the config. The transport follows no
//! redirect and reads at most [`MAX_ANSWER_BYTES`].

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use intents_client::json::base58;
use intents_client::remote::PublicDocuments;
use intents_spec::chain::cluster::Cluster;
use intents_spec::Address;

use crate::builder_program::Deployment;
use crate::profiles::public_host;

const MAX_ANSWER_BYTES: usize = 8 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(2);
/// The API caches its own answer for about 5 minutes, so a longer time adds little delay.
const ANSWERED_FOR: Duration = Duration::from_secs(10 * 60);
/// A service that did not answer is asked again after this time, so each request does not wait.
const UNANSWERED_FOR: Duration = Duration::from_secs(30);
/// The most deployments that the cache holds. A full cache forgets every entry.
const MAX_CACHED: usize = 512;
const MAX_TEXT: usize = 512;

/// The status of a builder program's deployed executable. There is no other state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum VerifiedBuild {
    /// A build of `repository` at `commit` gives the deployed executable, whose hash is
    /// `verifiedHash`. A client links `repository` only when it is an `https://` URL.
    Verified {
        repository: String,
        commit: Option<String>,
        #[serde(rename = "verifiedHash")]
        verified_hash: String,
    },
    /// The service answered, and no build of the deployed executable is verified.
    Unverified,
    /// No status: the cluster has no verification service, or it did not answer.
    NotChecked { reason: String },
}

impl VerifiedBuild {
    pub(crate) fn not_checked(reason: &str) -> Self {
        Self::NotChecked { reason: reason.to_owned() }
    }
}

/// The fields of a `/status` answer that the status reads.
#[derive(Deserialize)]
struct StatusAnswer {
    is_verified: bool,
    on_chain_hash: String,
    executable_hash: String,
    repo_url: String,
    commit: String,
}

/// The status that a `/status` answer gives for the executable whose hash is `computed`.
pub(crate) fn status_of(answer: Option<Value>, computed: &str) -> VerifiedBuild {
    let Some(answer) = answer else {
        return VerifiedBuild::not_checked("the verification service did not answer");
    };

    let parsed = serde_json::from_value::<StatusAnswer>(answer).ok().filter(|answer| {
        let text = |value: &str| value.len() <= MAX_TEXT && !value.chars().any(char::is_control);

        text(&answer.on_chain_hash) && text(&answer.executable_hash) && text(&answer.repo_url) && text(&answer.commit)
    });
    let Some(answer) = parsed else {
        return VerifiedBuild::not_checked("the verification service answered in an unknown form");
    };

    let matches = |hash: &str| hash.len() == 64 && hash.eq_ignore_ascii_case(computed);
    if !answer.is_verified || !matches(&answer.on_chain_hash) || !matches(&answer.executable_hash) {
        return VerifiedBuild::Unverified;
    }

    let commit = Some(answer.commit).filter(|commit| !commit.is_empty() && commit != "None");

    VerifiedBuild::Verified { repository: answer.repo_url, commit, verified_hash: computed.to_owned() }
}

/// The program and the deployment that an answer is about. A redeploy changes the key.
#[derive(Clone, PartialEq, Eq, Hash)]
struct DeploymentKey {
    program: Address,
    deploy_slot: u64,
    executable_hash: String,
}

struct Cached {
    at: Instant,
    status: VerifiedBuild,
}

struct StatusApi {
    base: String,
    documents: PublicDocuments,
}

/// The configured verification service of the cluster, if any, and a cache of its answers.
pub struct VerifiedBuilds {
    api: Option<StatusApi>,
    cache: Mutex<HashMap<DeploymentKey, Cached>>,
}

/// The OtterSec service of each cluster. Localnet has none.
pub fn default_base(cluster: Cluster) -> Option<&'static str> {
    match cluster {
        Cluster::Mainnet => Some("https://verify.osec.io"),
        Cluster::Devnet => Some("https://verify-devnet.osec.io"),
        Cluster::Localnet => None,
    }
}

impl VerifiedBuilds {
    /// A cache that checks nothing, as on a cluster without a verification service.
    pub fn off() -> Self {
        Self { api: None, cache: Mutex::new(HashMap::new()) }
    }

    /// Asks the service at `base`, which must be `https://<public host>` with no path.
    pub fn at(base: &str) -> Result<Self, String> {
        let host = base.strip_prefix("https://").and_then(public_host);
        let base = host.map(|host| format!("https://{host}")).ok_or("the verified-builds API is not https://<host>")?;
        let documents = PublicDocuments::new(FETCH_TIMEOUT, MAX_ANSWER_BYTES).map_err(|error| error.to_string())?;

        Ok(Self { api: Some(StatusApi { base, documents }), cache: Mutex::new(HashMap::new()) })
    }

    pub(crate) async fn status(&self, program: &Address, deployment: &Deployment) -> VerifiedBuild {
        let Some(api) = &self.api else {
            return VerifiedBuild::not_checked("this cluster has no verification service");
        };

        let key = DeploymentKey {
            program: *program,
            deploy_slot: deployment.deploy_slot,
            executable_hash: deployment.executable_hash.clone(),
        };
        if let Some(status) = self.cached(&key) {
            return status;
        }

        let answer = api.documents.get_json(&format!("{}/status/{}", api.base, base58(program))).await.ok();
        let status = status_of(answer, &deployment.executable_hash);
        self.remember(key, status.clone());

        status
    }

    fn cached(&self, key: &DeploymentKey) -> Option<VerifiedBuild> {
        let cache = self.cache.lock().ok()?;
        let entry = cache.get(key)?;
        let lasts = match entry.status {
            VerifiedBuild::NotChecked { .. } => UNANSWERED_FOR,
            VerifiedBuild::Verified { .. } | VerifiedBuild::Unverified => ANSWERED_FOR,
        };

        (entry.at.elapsed() < lasts).then(|| entry.status.clone())
    }

    fn remember(&self, key: DeploymentKey, status: VerifiedBuild) {
        let Ok(mut cache) = self.cache.lock() else { return };
        if cache.len() >= MAX_CACHED {
            cache.clear();
        }

        cache.insert(key, Cached { at: Instant::now(), status });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HASH: &str = "6877a5b732b3494b828a324ec846d526d962223959534dbaf4209e0da3b2d6a9";

    /// A `/status` answer as `verify.osec.io` gave it for Phoenix on 2026-12-29.
    fn answer(is_verified: bool, hash: &str, repository: &str) -> Value {
        json!({
            "is_verified": is_verified,
            "message": "On chain program verified",
            "on_chain_hash": hash,
            "executable_hash": hash,
            "repo_url": repository,
            "commit": "None",
            "last_verified_at": "2024-12-12T13:23:28.496764",
            "is_frozen": false,
            "is_closed": false,
        })
    }

    #[test]
    fn a_service_that_does_not_answer_checks_nothing() {
        assert_eq!(status_of(None, HASH), VerifiedBuild::not_checked("the verification service did not answer"));
        assert!(matches!(status_of(Some(json!({ "is_verified": "yes" })), HASH), VerifiedBuild::NotChecked { .. }));
        assert!(matches!(status_of(Some(json!([])), HASH), VerifiedBuild::NotChecked { .. }));
    }

    #[test]
    fn a_build_is_verified_only_for_the_hash_that_the_service_computed() {
        let repository = "https://github.com/Ellipsis-Labs/phoenix-v1";

        assert_eq!(
            status_of(Some(answer(true, HASH, repository)), HASH),
            VerifiedBuild::Verified { repository: repository.to_owned(), commit: None, verified_hash: HASH.to_owned() }
        );
        assert_eq!(status_of(Some(answer(true, &HASH.replace('6', "7"), repository)), HASH), VerifiedBuild::Unverified);
        assert_eq!(status_of(Some(answer(false, HASH, repository)), HASH), VerifiedBuild::Unverified);
        assert_eq!(status_of(Some(answer(true, "", "")), HASH), VerifiedBuild::Unverified);
    }

    #[test]
    fn the_status_names_the_commit_and_keeps_a_repository_that_is_not_a_link() {
        let mut stated = answer(true, HASH, "git@github.com:acme/builder.git");
        stated["commit"] = json!("8527ca1b");

        assert_eq!(
            status_of(Some(stated), HASH),
            VerifiedBuild::Verified {
                repository: "git@github.com:acme/builder.git".to_owned(),
                commit: Some("8527ca1b".to_owned()),
                verified_hash: HASH.to_owned(),
            }
        );
        assert!(matches!(status_of(Some(answer(true, HASH, "line\nbreak")), HASH), VerifiedBuild::NotChecked { .. }));
    }

    #[test]
    fn the_base_is_a_public_https_host() {
        assert!(VerifiedBuilds::at("https://verify-devnet.osec.io").is_ok());
        assert!(VerifiedBuilds::at("http://verify.osec.io").is_err());
        assert!(VerifiedBuilds::at("https://127.0.0.1").is_err());
        assert!(VerifiedBuilds::at("https://verify.osec.io/status").is_err());
        assert_eq!(default_base(Cluster::Localnet), None);
    }

    #[tokio::test]
    async fn a_cluster_without_a_service_checks_nothing() {
        let deployment = Deployment {
            program_data: base58(&Address([2; 32])),
            deploy_slot: 1,
            upgrade: crate::builder_program::Upgrade::Immutable,
            executable_hash: HASH.to_owned(),
        };

        assert_eq!(
            VerifiedBuilds::off().status(&Address([1; 32]), &deployment).await,
            VerifiedBuild::not_checked("this cluster has no verification service")
        );
    }
}
