use intents_compiler::{Catalog, CompiledIntent};
use intents_planner::{Delivery, IntentDocuments, OutputIntent, Payers, PlanRequest};
use intents_spec::Address;

use crate::ORGANIZATIONS;
/// The three documents of one intent, compiled, and the accounts that pay for its plan.
pub struct Documents {
    pub interface: Vec<u8>,
    pub implementation: Vec<u8>,
    pub intent: Vec<u8>,
    pub fee_payer: Address,
    pub rent_payer: Address,
    pub delivery: Delivery,
}

impl Documents {
    /// Compiles the interfaces, then the implementations, then the intent, as `intents prepare`
    /// does. The error is the rendered findings.
    pub fn compile(
        interfaces: &[&str],
        implementations: &[&str],
        intent: &str,
        fee_payer: &solana_address::Address,
    ) -> Result<Self, String> {
        let catalog = ORGANIZATIONS.iter().try_fold(Catalog::default(), |catalog, name| {
            intents_registry_client::organization_address(name)
                .map(|publisher| catalog.with_publisher(name, publisher))
                .map_err(|error| error.to_string())
        })?;
        let definitions =
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass"));
        let mut catalog = catalog
            .compile_read_interfaces(&definitions.join("interfaces"))
            .compile_read_implementations(&definitions.join("implementations"));

        for text in interfaces {
            catalog.compile_interface(text).map_err(|report| report.render("interface.json", text))?;
        }

        for text in implementations {
            catalog.compile_implementation(text).map_err(|report| report.render("implementation.json", text))?;
        }

        let compiled = catalog.compile_intent(intent).map_err(|report| report.render("intent.json", intent))?;

        Ok(Self::from_compiled(compiled, fee_payer))
    }

    /// The documents of `compiled`. `fee_payer` pays the fee and the rent of the plan.
    pub fn from_compiled(compiled: CompiledIntent<'_>, fee_payer: &solana_address::Address) -> Self {
        Self {
            interface: compiled.interface.bytes.clone(),
            implementation: compiled.implementation.bytes.clone(),
            intent: compiled.bytes,
            fee_payer: Address(fee_payer.to_bytes()),
            rent_payer: Address(fee_payer.to_bytes()),
            delivery: Delivery::Registry,
        }
    }

    /// The documents planned with only the built instructions, for a builder's own tests.
    pub fn built_only(self) -> Self {
        Self { delivery: Delivery::BuiltOnly, ..self }
    }

    /// The documents with `rent_payer` paying the plan's rent in place of the fee payer.
    pub fn with_rent_payer(self, rent_payer: &solana_address::Address) -> Self {
        Self { rent_payer: Address(rent_payer.to_bytes()), ..self }
    }

    /// A plan of this intent alone, with no priority fee.
    pub fn request(&self) -> PlanRequest<'_> {
        PlanRequest {
            intents: vec![self.as_intent()],
            payers: Payers { fee: &self.fee_payer, rent: &self.rent_payer },
            priority_fee_lamports: 0,
            valid_for_seconds: intents_compiler::DEFAULT_VALID_FOR_SECONDS,
            expires_at: None,
            labels: None,
            display_names: &[],
            delivery: self.delivery,
            principal: None,
            issued_at: 0,
            relay_fee: None,
        }
    }

    pub fn as_intent(&self) -> IntentDocuments<'_> {
        IntentDocuments {
            interface: &self.interface,
            implementation: &self.implementation,
            intent: &self.intent,
            output_intents: &[],
        }
    }
}

impl Documents {
    /// This intent as the output intent of another intent's output, with `rent_payer` paying its rent.
    pub fn as_output_intent(&self, rent_payer: Address) -> OutputIntent<'_> {
        OutputIntent {
            interface: &self.interface,
            implementation: &self.implementation,
            intent: &self.intent,
            rent_payer,
        }
    }
}
