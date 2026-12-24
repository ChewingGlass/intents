//! The staged landing of a program upgrade with its changed documents (design section 4.4).
//!
//! 1. Stage: publish each new version above its head, unapproved, interfaces first. Each vault
//!    transaction of the stage begins by turning off the approval policy of each interface whose
//!    approve authority is ours, so no publish approves a version, in any execution order.
//! 2. Flip, one vault transaction: refuse each old head, upgrade the program, write its IDL, move
//!    each head to the new version, approve the new versions, and turn the policies back on.
//!
//! The order needs no Squads feature. The flip is atomic, so the upgrade and the new documents land
//! together or not at all. The flip moves the head of every changed document, and the registry moves
//! a head only to a published version that is not removed. So the flip fails until every stage
//! transaction has executed. Loader v3 makes the upgrade effective in the next slot. Until then the
//! program cannot run, so no transaction runs a new document with the old program.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::error::CliError;
use crate::sources::{read_lock, Lock};

/// A `versions.lock.json` of the deployed release, and the path that a refusal names.
pub struct DeployedLock {
    pub path: PathBuf,
    pub text: String,
}

/// The heads that the registry serves for each organization that lands. A landing plans only the
/// documents of those organizations, so a document of another organization does not look new.
pub struct DeployedRelease {
    pub heads: Lock,
    organizations: BTreeSet<String>,
}

impl DeployedRelease {
    /// Each lock holds the documents of exactly one organization.
    pub fn read(locks: &[DeployedLock]) -> Result<Self, CliError> {
        let read = locks.iter().map(|lock| {
            let heads = read_lock(&lock.path, &lock.text)?;
            let organizations: BTreeSet<String> = heads.keys().filter_map(|id| organization(id)).collect();

            match organizations.len() {
                1 => Ok(heads),
                count => Err(format!("{} names {count} organizations; a lock names one", lock.path.display()).into()),
            }
        });
        let heads: Lock = read.collect::<Result<Vec<Lock>, CliError>>()?.into_iter().flatten().collect();
        let organizations = heads.keys().filter_map(|id| organization(id)).collect();

        Ok(Self { heads, organizations })
    }

    pub fn lands(&self, id: &str) -> bool {
        organization(id).is_some_and(|organization| self.organizations.contains(&organization))
    }
}

/// A document whose bytes the upgrade changes.
pub struct Change {
    pub id: String,
    pub head: Option<String>,
    pub next: String,
    /// The interface that an implementation implements. `None` for an interface.
    pub interface: Option<String>,
}

impl Change {
    /// Whether this organization approves the implementation, so a flip can approve it.
    pub(super) fn approved_by_us(&self) -> bool {
        self.interface.as_deref().is_some_and(|interface| organization(interface) == organization(&self.id))
    }
}

fn organization(id: &str) -> Option<String> {
    id.split_once('/').map(|(organization, _)| organization.to_owned())
}

pub fn landing(changes: &[Change]) -> Value {
    let (interfaces, implementations): (Vec<&Change>, Vec<&Change>) =
        changes.iter().partition(|change| change.interface.is_none());
    let policies: BTreeSet<&str> = implementations
        .iter()
        .filter(|change| change.approved_by_us())
        .filter_map(|change| change.interface.as_deref())
        .collect();
    let policy = |on: &'static str| {
        policies.iter().map(move |interface| format!("update_approvals {interface}: approveNewVersions {on}"))
    };
    let set_head = |change: &&Change| format!("set_head {}@{}", change.id, change.next);

    let stage: Vec<String> = policy("off")
        .chain(
            interfaces
                .iter()
                .chain(&implementations)
                .map(|change| format!("publish {}@{} unapproved", change.id, change.next)),
        )
        .collect();

    let ours = || implementations.iter().filter(|change| change.approved_by_us());
    let refuse = implementations.iter().flat_map(|change| match (change.approved_by_us(), change.head.as_deref()) {
        (true, Some(head)) => vec![format!("unapprove {}@{head}", change.id)],
        (true, None) => Vec::new(),
        (false, head) => {
            std::iter::once(set_head(change)).chain(head.map(|head| format!("remove {}@{head}", change.id))).collect()
        }
    });
    let upgrade = ["upgrade the program", "write the IDL with SetData"].map(str::to_owned);
    let flip: Vec<String> = refuse
        .chain(upgrade)
        .chain(interfaces.iter().chain(ours()).map(set_head))
        .chain(ours().map(|change| format!("approve {}@{}", change.id, change.next)))
        .chain(policy("on"))
        .collect();

    json!({ "stage": stage, "flip": flip })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{landing, Change, DeployedLock, DeployedRelease};

    fn lock(path: &str, ids: &[&str]) -> DeployedLock {
        let heads: serde_json::Map<String, serde_json::Value> = ids
            .iter()
            .map(|id| {
                ((*id).to_owned(), json!({ "version": "1.0.0", "sha256": "00", "implements": "", "facets": "00" }))
            })
            .collect();
        DeployedLock { path: path.into(), text: serde_json::Value::Object(heads).to_string() }
    }

    #[test]
    fn a_landing_holds_only_the_organizations_of_its_locks() {
        let release = DeployedRelease::read(&[
            lock("acme.xyz/versions.lock.json", &["acme.xyz/vault.deposit"]),
            lock("ore.com/versions.lock.json", &["ore.com/miner.mine", "ore.com/miner.claim"]),
        ])
        .unwrap();

        assert_eq!(release.heads.len(), 3);
        assert!(release.lands("acme.xyz/vault.swap") && release.lands("ore.com/new.document"));
        assert!(!release.lands("chewing.glass/splToken.transfer"));
    }

    #[test]
    fn a_lock_of_no_organization_or_of_two_is_refused() {
        let mixed = lock("mixed.json", &["acme.xyz/vault.deposit", "ore.com/miner.mine"]);
        let empty = DeployedLock { path: "empty.json".into(), text: "{}".into() };
        let broken = DeployedLock { path: "broken.json".into(), text: "not json".into() };

        assert_eq!(
            DeployedRelease::read(&[mixed]).err(),
            Some("mixed.json names 2 organizations; a lock names one".into())
        );
        assert_eq!(
            DeployedRelease::read(&[empty]).err(),
            Some("empty.json names 0 organizations; a lock names one".into())
        );
        assert!(DeployedRelease::read(&[broken]).is_err());
    }

    fn change(id: &str, head: Option<&str>, next: &str, interface: Option<&str>) -> Change {
        Change { id: id.into(), head: head.map(Into::into), next: next.into(), interface: interface.map(Into::into) }
    }

    #[test]
    fn the_flip_moves_the_head_of_every_changed_document() {
        let changes = [
            change("acme.xyz/vault.generated.deposit", Some("1.0.0"), "2.0.0", None),
            change("acme.xyz/vault.deposit", Some("1.0.0"), "1.0.1", Some("acme.xyz/vault.generated.deposit")),
            change("acme.xyz/vault.swap", Some("1.2.0"), "1.3.0", Some("chewing.glass/token.swap")),
            change("acme.xyz/vault.send", None, "1.0.0", Some("chewing.glass/token.transfer")),
        ];

        assert_eq!(
            landing(&changes),
            json!({
                "stage": [
                    "update_approvals acme.xyz/vault.generated.deposit: approveNewVersions off",
                    "publish acme.xyz/vault.generated.deposit@2.0.0 unapproved",
                    "publish acme.xyz/vault.deposit@1.0.1 unapproved",
                    "publish acme.xyz/vault.swap@1.3.0 unapproved",
                    "publish acme.xyz/vault.send@1.0.0 unapproved",
                ],
                "flip": [
                    "unapprove acme.xyz/vault.deposit@1.0.0",
                    "set_head acme.xyz/vault.swap@1.3.0",
                    "remove acme.xyz/vault.swap@1.2.0",
                    "set_head acme.xyz/vault.send@1.0.0",
                    "upgrade the program",
                    "write the IDL with SetData",
                    "set_head acme.xyz/vault.generated.deposit@2.0.0",
                    "set_head acme.xyz/vault.deposit@1.0.1",
                    "approve acme.xyz/vault.deposit@1.0.1",
                    "update_approvals acme.xyz/vault.generated.deposit: approveNewVersions on",
                ],
            })
        );
    }
}
