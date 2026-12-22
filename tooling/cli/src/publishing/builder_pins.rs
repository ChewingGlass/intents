//! The registry runs a direct implementation whose recipe calls a builder only when its version pins
//! that builder's deployment. A direct call has no postconditions, so the pin is the only control
//! over what an upgraded builder does.

use intents_client::json::base58;
use intents_compiler::{Catalog, CompiledImplementation, Id};
use intents_registry_client::builder_program_data_address;
use intents_spec::builder::pin::BuilderPin;
use intents_spec::chain::loader::program_data_slot;
use intents_spec::wire::DocumentKind;
use intents_spec::{Address, AddressSource, Implementation, RecipeKind, Runs};

use crate::tree::Kind;

use super::{index_of, place, sorted_implementations, Step, StepSigner, StepTransaction, Sync};

impl Sync<'_> {
    /// The program data account of each builder that a direct implementation calls.
    pub(super) fn builder_addresses(catalog: &Catalog) -> Result<Vec<Address>, String> {
        sorted_implementations(catalog)
            .into_iter()
            .filter_map(|implementation| direct_builder(implementation).transpose())
            .map(|builder| builder_program_data_address(&builder?).map_err(|error| error.to_string()))
            .collect()
    }

    /// A pin of the deployed builder for each approved version that needs one. A held pin never
    /// changes, so a builder that was deployed again needs a new version.
    pub(super) fn builder_pin_steps(&self, interface: &Id) -> Result<Vec<Step>, String> {
        let Some(settings) = self.index_settings(Kind::Interface, interface) else { return Ok(Vec::new()) };
        let interface_index = index_of(DocumentKind::Interface, interface)?;
        let approved = settings.approvals.iter().flat_map(|approved| {
            let versions = approved.current_versions(self.catalog);

            self.catalog.implementations().filter(move |implementation| {
                implementation.id == approved.id && versions.contains(&implementation.version)
            })
        });

        approved
            .filter_map(|implementation| self.builder_pin_step(interface, &interface_index, implementation).transpose())
            .collect()
    }

    fn builder_pin_step(
        &self,
        interface: &Id,
        interface_index: &Address,
        implementation: &CompiledImplementation,
    ) -> Result<Option<Step>, String> {
        let Some(program) = direct_builder(implementation)? else { return Ok(None) };
        let label = format!("{}@{}", implementation.id, implementation.version);
        let pin = BuilderPin { program, deployment_slot: self.deployment_slot(&program)? };
        let approval = self.approval(interface, interface_index, &implementation.id)?;
        let held =
            self.index(&approval.implementation_index)?.and_then(|index| index.builder_pin(&implementation.version));

        match held {
            Some(held) if held == pin => return Ok(None),
            Some(held) => {
                return Err(format!(
                    "{label} pins its builder {} at slot {}, and the cluster runs the deployment of slot {}. Give {} \
                     its next version and an empty `sha256` in versions.lock.json, then publish that version.",
                    base58(&held.program),
                    held.deployment_slot,
                    pin.deployment_slot,
                    implementation.id
                ))
            }
            None => {}
        }

        let version_account = place(DocumentKind::Implementation, &implementation.id, &implementation.version)?.version;
        let instruction = approval
            .set_builder_pin(&self.authority, &implementation.version, &version_account, pin)
            .map_err(|error| error.to_string())?;
        let transaction =
            StepTransaction { signer: StepSigner::Authority, instructions: vec![instruction], intent: None };

        Ok(Some(Step {
            description: format!("pin the builder {} of {label} at slot {}", base58(&program), pin.deployment_slot),
            transactions: vec![transaction],
        }))
    }

    fn deployment_slot(&self, program: &Address) -> Result<u64, String> {
        let address = builder_program_data_address(program).map_err(|error| error.to_string())?;

        self.accounts.get(&address).and_then(|account| program_data_slot(&account.data)).ok_or_else(|| {
            format!("the cluster holds no deployment of the builder {}, so no pin can name it", base58(program))
        })
    }
}

/// The builder that a direct implementation calls, or `None` for one that needs no pin.
fn direct_builder(implementation: &CompiledImplementation) -> Result<Option<Address>, String> {
    let failed = |error| format!("{}: {error}", implementation.id);
    let view = Implementation::parse(&implementation.bytes).map_err(failed)?;

    if view.runs().map_err(failed)? != Runs::Direct || view.recipe().map_err(failed)? != RecipeKind::Program {
        return Ok(None);
    }

    static_program(&view)
        .map(Some)
        .ok_or_else(|| format!("{}: the recipe names its builder by no static address", implementation.id))
}

fn static_program(view: &Implementation<'_>) -> Option<Address> {
    let call = view.instructions().ok()?.first()?;
    let program = view.accounts().ok()?.get(usize::from(call.program))?.address().ok()?;
    let AddressSource::Static { address, .. } = program else { return None };

    view.implementation_addresses().ok()?.get(usize::from(address)).copied()
}
