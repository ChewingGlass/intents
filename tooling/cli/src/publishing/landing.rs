//! The staged landing of a program upgrade with its changed documents (design section 4.4). Every
//! window fails closed: a changed implementation is refused between the two flips, and never runs
//! with documents of the other program.
//!
//! 1. Stage: turn off the approval policy of each interface whose approve authority is ours, then
//!    publish each new version above its head, unapproved. No client plans a version above the head.
//! 2. Transaction 1: unapprove each changed head, so the old versions are refused, then upgrade the
//!    program and write its IDL. Where another organization approves, move the head and remove the
//!    old version instead.
//! 3. Transaction 2, a slot later: move each head to the new version and approve it, then turn each
//!    approval policy back on.

use std::collections::BTreeSet;

use serde_json::{json, Value};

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
        let organization = |id: &str| id.split('/').next().map(str::to_owned);
        self.interface.as_deref().is_some_and(|interface| organization(interface) == organization(&self.id))
    }
}

pub fn landing(changes: &[Change]) -> Value {
    let (interfaces, implementations): (Vec<&Change>, Vec<&Change>) =
        changes.iter().partition(|change| change.interface.is_none());
    let policies: BTreeSet<&str> = implementations
        .iter()
        .filter(|change| change.approved_by_us())
        .filter_map(|change| change.interface.as_deref())
        .collect();

    let stage: Vec<String> = policies
        .iter()
        .map(|interface| format!("update_approvals {interface}: approveNewVersions off"))
        .chain(
            interfaces
                .iter()
                .chain(&implementations)
                .map(|change| format!("publish {}@{} unapproved", change.id, change.next)),
        )
        .collect();
    let close: Vec<String> = implementations
        .iter()
        .filter_map(|change| Some((change, change.head.as_deref()?)))
        .flat_map(|(change, head)| match change.approved_by_us() {
            true => vec![format!("unapprove {}@{head}", change.id)],
            false => vec![format!("set_head {}@{}", change.id, change.next), format!("remove {}@{head}", change.id)],
        })
        .collect();
    let open: Vec<String> = implementations
        .iter()
        .filter(|change| change.approved_by_us())
        .flat_map(|change| {
            [format!("set_head {}@{}", change.id, change.next), format!("approve {}@{}", change.id, change.next)]
        })
        .chain(policies.iter().map(|interface| format!("update_approvals {interface}: approveNewVersions on")))
        .collect();

    let upgrade = ["upgrade the program", "write the IDL with SetData"].map(str::to_owned);
    let first: Vec<String> = close.into_iter().chain(upgrade).collect();

    json!({ "stage": stage, "transaction1": first, "transaction2": open })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{landing, Change};

    fn change(id: &str, head: Option<&str>, next: &str, interface: Option<&str>) -> Change {
        Change { id: id.into(), head: head.map(Into::into), next: next.into(), interface: interface.map(Into::into) }
    }

    #[test]
    fn the_first_flip_only_refuses_and_the_second_only_enables() {
        let changes = [
            change("acme.xyz/vault.generated.deposit", Some("1.0.0"), "2.0.0", None),
            change("acme.xyz/vault.deposit", Some("1.0.0"), "1.0.1", Some("acme.xyz/vault.generated.deposit")),
            change("acme.xyz/vault.swap", Some("1.2.0"), "1.3.0", Some("chewing.glass/token.swap")),
        ];

        assert_eq!(
            landing(&changes),
            json!({
                "stage": [
                    "update_approvals acme.xyz/vault.generated.deposit: approveNewVersions off",
                    "publish acme.xyz/vault.generated.deposit@2.0.0 unapproved",
                    "publish acme.xyz/vault.deposit@1.0.1 unapproved",
                    "publish acme.xyz/vault.swap@1.3.0 unapproved",
                ],
                "transaction1": [
                    "unapprove acme.xyz/vault.deposit@1.0.0",
                    "set_head acme.xyz/vault.swap@1.3.0",
                    "remove acme.xyz/vault.swap@1.2.0",
                    "upgrade the program",
                    "write the IDL with SetData",
                ],
                "transaction2": [
                    "set_head acme.xyz/vault.deposit@1.0.1",
                    "approve acme.xyz/vault.deposit@1.0.1",
                    "update_approvals acme.xyz/vault.generated.deposit: approveNewVersions on",
                ],
            })
        );
    }
}
