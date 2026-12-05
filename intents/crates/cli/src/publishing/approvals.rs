use sdp_intents_compiler::Id;
use sdp_intents_registry_client::Approval;
use sdp_intents_spec::wire::DocumentKind;
use sdp_intents_spec::Address;

use crate::lint::publisher;
use crate::tree::Kind;

use serde_json::Value;

use super::{index_of, intent_step, step, RegistryIntent, Step, Sync};
impl Sync<'_> {
    pub(super) fn policy_step(&self, interface: &Id) -> Result<Option<Step>, String> {
        let wanted =
            self.index_settings(Kind::Interface, interface).is_some_and(|settings| settings.approve_new_versions);
        let index = index_of(DocumentKind::Interface, interface)?;
        let current = self.index(&index)?.is_some_and(|view| view.approve_new_versions());

        if current == wanted {
            return Ok(None);
        }

        let instruction = self.change(interface, index).set_approval_policy(wanted);
        let inputs = [("interface", Value::from(interface.to_string())), ("approveNewVersions", Value::Bool(wanted))];
        let intent = RegistryIntent {
            interface: "registry.setApprovalPolicy",
            inputs: inputs.into_iter().map(|(name, value)| (name.to_owned(), value)).collect(),
        };
        let description = format!("set approveNewVersions of {interface} to {wanted}");

        Ok(Some(intent_step(description, vec![instruction], intent)))
    }

    pub(super) fn approval_steps(&self, interface: &Id) -> Result<Vec<Step>, String> {
        let Some(settings) = self.index_settings(Kind::Interface, interface).filter(|_| !self.by_intents) else {
            return Ok(Vec::new());
        };
        let interface_index = index_of(DocumentKind::Interface, interface)?;

        settings
            .approvals
            .iter()
            .map(|implementation| {
                let approval = self.approval(interface, &interface_index, &implementation.id)?;
                let approved =
                    self.index(&interface_index)?.is_some_and(|view| view.approves(&approval.implementation_index));
                let description = format!("approve {} for {interface}", implementation.id);

                Ok((!approved).then(|| step(description, vec![approval.approve_implementation(&self.authority)])))
            })
            .filter_map(Result::transpose)
            .collect()
    }

    /// A version that is new and that the interface approves at publish needs no approval.
    pub(super) fn version_approval_steps(&self, interface: &Id) -> Result<Vec<Step>, String> {
        let Some(settings) = self.index_settings(Kind::Interface, interface) else { return Ok(Vec::new()) };
        let interface_index = index_of(DocumentKind::Interface, interface)?;
        let mut steps = Vec::new();

        for implementation in &settings.approvals {
            let approval = self.approval(interface, &interface_index, &implementation.id)?;

            for version in &implementation.versions {
                let entry = self.index(&approval.implementation_index)?.and_then(|view| view.entry(version));
                let approved_at_publish = entry.is_none() && settings.approve_new_versions;

                if entry.is_some_and(|entry| entry.approved) || approved_at_publish {
                    continue;
                }

                let versioned = format!("{}@{}", implementation.id, *version);
                let inputs = [
                    ("interface", Value::from(interface.to_string())),
                    ("implementation", Value::from(versioned.clone())),
                ];
                let intent = RegistryIntent {
                    interface: "registry.approve",
                    inputs: inputs.into_iter().map(|(name, value)| (name.to_owned(), value)).collect(),
                };
                steps.push(intent_step(
                    format!("approve {versioned}"),
                    vec![approval.approve_version(version)],
                    intent,
                ));
            }
        }

        Ok(steps)
    }

    pub(super) fn approval(
        &self,
        interface: &Id,
        interface_index: &Address,
        implementation: &Id,
    ) -> Result<Approval, String> {
        Ok(Approval {
            authority: self.authority,
            organization: publisher(&interface.organization),
            interface_index: *interface_index,
            implementation_index: index_of(DocumentKind::Implementation, implementation)?,
        })
    }
}
