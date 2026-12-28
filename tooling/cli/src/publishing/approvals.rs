use intents_compiler::Id;
use intents_registry_client::Approval;
use intents_spec::wire::DocumentKind;
use intents_spec::Address;

use crate::error::CliError;
use crate::lint::publisher;
use crate::tree::Kind;

use serde_json::Value;

use super::{index_of, intent_step, PublishPlan, RegistryIntent, Step};
impl PublishPlan<'_> {
    pub(super) fn policy_step(&self, interface: &Id) -> Result<Option<Step>, CliError> {
        let wanted =
            self.index_settings(Kind::Interface, interface).is_some_and(|settings| settings.approve_new_versions);
        let index = index_of(DocumentKind::Interface, interface)?;
        let current = self.index(&index)?.is_some_and(|view| view.approve_new_versions());

        if current == wanted {
            return Ok(None);
        }

        let instruction = self.change(interface, index).set_approval_policy(wanted);
        let inputs = [("interface", Value::from(interface.to_string())), ("approveNewVersions", Value::Bool(wanted))];
        let intent = RegistryIntent::by_authority("registry.setApprovalPolicy", &inputs);
        let description = format!("set approveNewVersions of {interface} to {wanted}");

        Ok(Some(intent_step(description, vec![instruction], intent)))
    }

    /// A version that is new and that the interface approves at publish needs no approval. The
    /// policy approves only versions of a listed implementation. The first approval of an
    /// implementation that the interface does not list lists it and clears every other approved
    /// bit, so a version that is approved now needs its approval again. The interface's organization
    /// approves an implementation of another organization too, once a run publishes that version.
    pub(super) fn version_approval_steps(&self, interface: &Id) -> Result<Vec<Step>, CliError> {
        let Some(settings) = self.index_settings(Kind::Interface, interface) else { return Ok(Vec::new()) };
        let interface_index = index_of(DocumentKind::Interface, interface)?;
        let mut steps = Vec::new();

        for implementation in &settings.approvals {
            let approval = self.approval(interface, &interface_index, &implementation.id)?;
            let listed =
                self.index(&interface_index)?.is_some_and(|view| view.approves(&approval.implementation_index));
            let implementation_index = self.index(&approval.implementation_index)?;
            let autoapprove = listed
                && settings.approve_new_versions
                && implementation_index.as_ref().is_some_and(|view| !view.has_builder_pins());

            for version in &implementation.current_versions(self.catalog) {
                let entry = implementation_index.as_ref().and_then(|view| view.entry(version));
                let approved_at_publish = entry.is_none() && autoapprove;
                let unpublished = entry.is_none() && !self.publishes_organization(&implementation.id.organization);

                if (listed && entry.is_some_and(|entry| entry.approved)) || approved_at_publish || unpublished {
                    continue;
                }

                let versioned = format!("{}@{}", implementation.id, *version);
                let inputs = [
                    ("interface", Value::from(interface.to_string())),
                    ("implementation", Value::from(versioned.clone())),
                ];
                let intent = RegistryIntent::by_authority("registry.approve", &inputs);
                steps.push(intent_step(
                    format!("approve {versioned} for {interface} as {}", interface.organization),
                    vec![approval.approve(&self.authority, version)],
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
    ) -> Result<Approval, CliError> {
        Ok(Approval {
            authority: self.authority,
            organization: publisher(&interface.organization),
            interface_index: *interface_index,
            implementation_index: index_of(DocumentKind::Implementation, implementation)?,
        })
    }
}
