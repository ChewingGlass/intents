//! The stated signers of a plan request (`DESIGN.md`, 4.21). An implementation that runs a stated
//! intent later can declare the address of each signer input of that intent other than the stated
//! payer (spec 1.10), such as a Squads vault transaction's ephemeral signers. A client sets each one
//! that the request leaves out, so the person never names one, and refuses another address. The
//! builder checks the same addresses when it builds.
//!
//! The derivation is the engine's, so it needs the outer intent compiled. Each left-out signer
//! compiles with a stand-in first, because no declared seed reads the stated intent.

use serde_json::{json, Map, Value};

use sdp_intents_compiler::{Catalog, IdRange};
use sdp_intents_engine::{NoAccounts, Payers, Recipe};
use sdp_intents_spec::{Address, BaseType, Implementation, Interface, RecipeKind};

use crate::json::base58;

/// Compiles in place of a signer that the request leaves out. No declared seed reads it.
const STAND_IN: Address = Address([0; 32]);

/// Sets the stated signers of each intent of `request`, a plan request in JSON with amounts in base
/// units. A stated flow keeps its inputs, because its steps bind their own.
pub fn set_stated_signers(catalog: &Catalog, request: &mut Value) -> Result<(), String> {
    let intents = request.get_mut("intents").and_then(Value::as_array_mut).map(Vec::as_mut_slice).unwrap_or_default();

    intents.iter_mut().try_for_each(|intent| set_in_intent(catalog, intent))
}

fn set_in_intent(catalog: &Catalog, intent: &mut Value) -> Result<(), String> {
    let Some(outer) = Documents::of(catalog, intent) else { return Ok(()) };
    let implementation = Implementation::parse(outer.implementation).map_err(text)?;

    if implementation.stated_signers().map_err(text)?.is_none() {
        return Ok(());
    }

    let Some(input) = stated_input(outer.interface)? else { return Ok(()) };
    let Some(stated) = intent.pointer(&format!("/inputs/{input}")) else { return Ok(()) };
    let Some(signers) = StatedDocuments::of(catalog, stated)? else { return Ok(()) };

    let derived = Derived::of(catalog, intent, &input, &signers.inputs)?;
    let inputs = intent
        .pointer_mut(&format!("/inputs/{input}/inputs"))
        .and_then(Value::as_object_mut)
        .ok_or("the stated intent has no inputs")?;

    derived.set(inputs, &signers.inputs)
}

/// The interface and the implementation that an intent names, from the catalog.
struct Documents<'c> {
    interface: &'c [u8],
    implementation: &'c [u8],
}

impl<'c> Documents<'c> {
    fn of(catalog: &'c Catalog, intent: &Value) -> Option<Self> {
        let range = |key: &str| intent.get(key).and_then(Value::as_str).and_then(|text| IdRange::parse(text).ok());

        Some(Self {
            interface: &catalog.interface(&range("interface")?)?.bytes,
            implementation: &catalog.implementation(&range("implementation")?)?.bytes,
        })
    }
}

/// The name of the interface's `intent` input, which an interface states at most once.
fn stated_input(interface: &[u8]) -> Result<Option<String>, String> {
    let interface = Interface::parse(interface).map_err(text)?;
    let inputs = interface.inputs().map_err(text)?;
    let stated = inputs.iter().find(|input| input.value_type().is_ok_and(|kind| kind.base == BaseType::StatedIntent));

    stated.map(|input| Ok(String::from_utf8_lossy(interface.text(input.name).map_err(text)?).into_owned())).transpose()
}

/// The signer inputs of a stated intent that is no flow, in the interface's order.
struct StatedDocuments {
    inputs: Vec<SignerInput>,
}

struct SignerInput {
    name: String,
    optional: bool,
}

impl StatedDocuments {
    fn of(catalog: &Catalog, stated: &Value) -> Result<Option<Self>, String> {
        let Some(documents) = Documents::of(catalog, stated) else { return Ok(None) };
        let recipe = Implementation::parse(documents.implementation).and_then(|parsed| parsed.recipe());

        if recipe.map_err(text)? == RecipeKind::Flow {
            return Ok(None);
        }

        let interface = Interface::parse(documents.interface).map_err(text)?;
        let inputs = interface.inputs().map_err(text)?;
        let signers = inputs.iter().filter(|input| input.signer()).map(|input| {
            let name = interface.text(input.name).map_err(text)?;

            Ok(SignerInput { name: String::from_utf8_lossy(name).into_owned(), optional: input.optional() })
        });

        Ok(Some(Self { inputs: signers.collect::<Result<_, String>>()? }))
    }
}

/// The stated payer, and the declared address of each signer position.
struct Derived {
    payer: String,
    signers: Vec<String>,
}

impl Derived {
    /// Compiles the outer intent with a stand-in for each left-out signer, then derives the payer
    /// and an address for every signer input, which bounds the positions.
    fn of(catalog: &Catalog, intent: &Value, input: &str, signers: &[SignerInput]) -> Result<Self, String> {
        let mut standing_in = intent.clone();
        let inputs = standing_in.pointer_mut(&format!("/inputs/{input}/inputs")).and_then(Value::as_object_mut);
        let inputs = inputs.ok_or("the stated intent has no inputs")?;

        for signer in signers.iter().filter(|signer| !signer.optional) {
            if inputs.get(&signer.name).is_none_or(Value::is_null) {
                inputs.insert(signer.name.clone(), Value::from(base58(&STAND_IN)));
            }
        }

        let intent_text = json!({
            "spec": "sdp-intents@1.0",
            "kind": "intent",
            "interface": standing_in.get("interface"),
            "implementation": standing_in.get("implementation"),
            "inputs": standing_in.get("inputs"),
            "options": standing_in.get("options").cloned().unwrap_or_else(|| json!({})),
        })
        .to_string();
        let compiled =
            catalog.compile_intent(&intent_text).map_err(|report| report.render("the stated intent", &intent_text))?;
        let payers = Payers { fee: &STAND_IN, rent: &STAND_IN };
        let mut recipe =
            Recipe::parse(&compiled.interface.bytes, &compiled.implementation.bytes, &compiled.bytes, payers)
                .map_err(text)?;
        recipe.resolve(&NoAccounts).map_err(text)?;

        let payer = recipe.stated_payer().map_err(text)?.ok_or("the implementation names no stated payer")?;
        let signers = (0u8..)
            .take(signers.len())
            .map(|position| recipe.stated_signer(position).map(|address| base58(&address)).map_err(text))
            .collect::<Result<_, _>>()?;

        Ok(Self { payer: base58(payer), signers })
    }

    /// Each present signer input other than the payer takes the next position. A left-out one takes
    /// its address, an equal one stays, and another address is refused.
    fn set(&self, inputs: &mut Map<String, Value>, signers: &[SignerInput]) -> Result<(), String> {
        let mut positions = self.signers.iter().zip(0u8..);

        for signer in signers {
            let value = inputs.get(&signer.name).filter(|value| !value.is_null());

            if value.and_then(Value::as_str) == Some(self.payer.as_str()) || (signer.optional && value.is_none()) {
                continue;
            }

            let (expected, position) = positions.next().ok_or("the stated intent has more signers than inputs")?;

            match value {
                None => {
                    inputs.insert(signer.name.clone(), Value::from(expected.clone()));
                }
                Some(given) if given.as_str() == Some(expected) => {}
                Some(_) => {
                    return Err(format!(
                        "`{}` of the stated intent is its signer {position}, {expected}, which the implementation \
                         derives. Leave it out.",
                        signer.name
                    ))
                }
            }
        }

        Ok(())
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass/");
    const SQUADS: &str = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";
    const MULTISIG: Address = Address([5; 32]);

    fn catalog() -> Catalog {
        let read = |path: &str| std::fs::read_to_string(format!("{DEFINITIONS}{path}")).unwrap();
        let publisher = sdp_intents_registry_client::organization_address("chewing.glass").unwrap();
        let mut catalog = Catalog::default()
            .with_publisher("chewing.glass", publisher)
            .compile_read_interfaces(std::path::Path::new(&format!("{DEFINITIONS}interfaces")));
        for interface in ["interfaces/collectible/mint.json", "interfaces/multisig/propose.json"] {
            catalog.compile_interface(&read(interface)).unwrap();
        }
        for implementation in [
            "implementations/metaplex/core/mint/quote.json",
            "implementations/metaplex/core/mint.json",
            "implementations/squads/v4/propose/quote.json",
            "implementations/squads/v4/propose.json",
        ] {
            catalog.compile_implementation(&read(implementation)).unwrap();
        }

        catalog
    }

    fn squads_address(seeds: &[&[u8]]) -> Address {
        let program = Address(bs58::decode(SQUADS).into_vec().unwrap().try_into().unwrap());

        sdp_intents_engine::find_program_address(seeds, &program).unwrap()
    }

    fn vault() -> Address {
        squads_address(&[b"multisig", &MULTISIG.0, b"vault", &[0]])
    }

    /// The new account at position 0 is Squads' ephemeral signer 1 of the transaction at index 2.
    fn signer_one() -> String {
        let transaction = squads_address(&[b"multisig", &MULTISIG.0, b"transaction", &2u64.to_le_bytes()]);

        base58(&squads_address(&[b"multisig", &transaction.0, b"ephemeral_signer", &[1]]))
    }

    fn proposal(asset: Option<&str>) -> Value {
        let mut inputs = json!({ "owner": base58(&vault()), "name": "Glass", "uri": "https://chewing.glass/1.json", "maxPrice": "1" });
        if let Some(asset) = asset {
            inputs["asset"] = json!(asset);
        }

        json!({ "intents": [{
            "interface": "chewing.glass/multisig.propose@^1",
            "implementation": "chewing.glass/squads.v4.propose@^1",
            "inputs": { "member": base58(&MULTISIG), "multisig": base58(&MULTISIG), "transactionIndex": "2",
                "transaction": {
                    "interface": "chewing.glass/collectible.mint@^1",
                    "implementation": "chewing.glass/metaplex.core.mint@^1",
                    "inputs": inputs,
                } },
        }] })
    }

    /// The asset is the new account. The owner is the vault, which pays, so the asset takes the
    /// first declared position.
    #[test]
    fn sets_a_left_out_signer_to_the_declared_address_at_its_position() {
        let mut request = proposal(None);
        set_stated_signers(&catalog(), &mut request).unwrap();

        assert_eq!(request.pointer("/intents/0/inputs/transaction/inputs/asset"), Some(&json!(signer_one())));
    }

    #[test]
    fn keeps_the_declared_address_and_refuses_another() {
        let mut request = proposal(Some(&signer_one()));
        set_stated_signers(&catalog(), &mut request).unwrap();
        assert_eq!(request, proposal(Some(&signer_one())));

        let mut request = proposal(Some(&base58(&Address([9; 32]))));
        let refused = set_stated_signers(&catalog(), &mut request).unwrap_err();
        assert!(refused.contains("signer 0"), "{refused}");
    }
}
