//! The new accounts of a proposed intent (`DESIGN.md`, 4.7.1). Squads signs for a vault
//! transaction's ephemeral signers by seeds, and only while it executes that transaction. Signer 0
//! binds the stored checks. The stated intent's signer inputs other than the vault take signers 1,
//! 2, and so on, in the interface's order. The proposer sets each one that the request leaves out,
//! and the Squads builder refuses any other address.

use serde_json::Value;

use sdp_intents_compiler::{Catalog, IdRange};
use sdp_intents_planner::json::{base58, from_base58};
use sdp_intents_spec::{Address, Implementation, Interface, RecipeKind};

use crate::{ephemeral_signer_address, transaction_address, vault_address};

const SQUADS_PROPOSE: &str = "chewing.glass/squads.v4.propose";

/// Sets the new accounts of each Squads proposal in `request`, a plan request in JSON. A stated
/// flow keeps its inputs, because its steps bind their own.
pub fn set_new_accounts(catalog: &Catalog, request: &mut Value) -> Result<(), String> {
    let intents = request.get_mut("intents").and_then(Value::as_array_mut).map(Vec::as_mut_slice).unwrap_or_default();

    intents.iter_mut().filter(|intent| is_proposal(intent)).try_for_each(|intent| {
        let Some(proposal) = Proposal::of(intent)? else { return Ok(()) };
        let Some(stated) = intent.pointer_mut("/inputs/transaction") else { return Ok(()) };

        proposal.set(catalog, stated)
    })
}

fn is_proposal(intent: &Value) -> bool {
    let implementation =
        intent.get("implementation").and_then(Value::as_str).and_then(|text| IdRange::parse(text).ok());

    implementation.is_some_and(|range| range.id.to_string() == SQUADS_PROPOSE)
}

/// The vault transaction that a proposal creates, and the multisig's vault, which signs by seeds.
struct Proposal {
    transaction: Address,
    vault: Address,
}

impl Proposal {
    /// `None` when the request names no multisig or index yet: the compile then reports it.
    fn of(intent: &Value) -> Result<Option<Self>, String> {
        let multisig = intent.pointer("/inputs/multisig").and_then(Value::as_str).and_then(from_base58);
        let index = intent.pointer("/inputs/transactionIndex").and_then(|index| match index {
            Value::String(text) => text.parse().ok(),
            other @ (Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_)) => {
                other.as_u64()
            }
        });
        let (Some(multisig), Some(index)) = (multisig, index) else { return Ok(None) };

        Ok(Some(Self { transaction: transaction_address(&multisig, index)?, vault: vault_address(&multisig)? }))
    }

    fn set(&self, catalog: &Catalog, stated: &mut Value) -> Result<(), String> {
        let range = |key: &str| stated.get(key).and_then(Value::as_str).and_then(|text| IdRange::parse(text).ok());
        let (Some(interface), Some(implementation)) = (range("interface"), range("implementation")) else {
            return Ok(());
        };
        let interface = catalog.interface(&interface).ok_or("the stated intent's interface is not loaded")?;
        let implementation =
            catalog.implementation(&implementation).ok_or("the stated intent's implementation is not loaded")?;

        if Implementation::parse(&implementation.bytes).and_then(|parsed| parsed.recipe()).map_err(text)?
            == RecipeKind::Flow
        {
            return Ok(());
        }

        let signers = signer_inputs(&interface.bytes)?;
        let inputs =
            stated.get_mut("inputs").and_then(Value::as_object_mut).ok_or("the stated intent has no inputs")?;
        let vault = base58(&self.vault);
        let new_accounts: Vec<&SignerInput> = signers
            .iter()
            .filter(|signer| {
                let value = inputs.get(&signer.name).filter(|value| !value.is_null());

                value.and_then(Value::as_str) != Some(&vault) && !(signer.optional && value.is_none())
            })
            .collect();

        for (index, signer) in (1u8..).zip(new_accounts) {
            let expected = base58(&ephemeral_signer_address(&self.transaction, index)?);

            match inputs.get(&signer.name) {
                None | Some(Value::Null) => {
                    inputs.insert(signer.name.clone(), Value::String(expected));
                }
                Some(value) if value.as_str() == Some(&expected) => {}
                Some(_) => {
                    return Err(format!(
                        "`{}` of the proposed intent is the transaction's ephemeral signer {index}, {expected}, which \
                         the proposer sets. Leave it out.",
                        signer.name
                    ))
                }
            }
        }

        Ok(())
    }
}

/// A signer input of an interface, by name.
struct SignerInput {
    name: String,
    optional: bool,
}

fn signer_inputs(interface: &[u8]) -> Result<Vec<SignerInput>, String> {
    let interface = Interface::parse(interface).map_err(text)?;
    let inputs = interface.inputs().map_err(text)?;

    inputs
        .iter()
        .filter(|input| input.signer())
        .map(|input| {
            let name = interface.text(input.name).map_err(text)?;

            Ok(SignerInput { name: String::from_utf8_lossy(name).into_owned(), optional: input.optional() })
        })
        .collect()
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const MULTISIG: Address = Address([5; 32]);

    fn catalog() -> Catalog {
        let definitions = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass/");
        let read = |path: &str| std::fs::read_to_string(format!("{definitions}{path}")).unwrap();
        let publisher = sdp_intents_registry_client::organization_address("chewing.glass").unwrap();
        let mut catalog = Catalog::default().with_publisher("chewing.glass", publisher).compile_read_interfaces(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass/interfaces")),
        );
        catalog.compile_interface(&read("interfaces/collectible/mint.json")).unwrap();
        catalog.compile_implementation(&read("implementations/metaplex/core/mint/quote.json")).unwrap();
        catalog.compile_implementation(&read("implementations/metaplex/core/mint.json")).unwrap();

        catalog
    }

    fn proposal(asset: Option<&str>) -> Value {
        let vault = base58(&vault_address(&MULTISIG).unwrap());
        let mut inputs =
            json!({ "owner": vault, "name": "Glass", "uri": "https://chewing.glass/1.json", "maxPrice": "1" });
        if let Some(asset) = asset {
            inputs["asset"] = json!(asset);
        }

        json!({ "intents": [{
            "interface": "chewing.glass/multisig.propose@^1",
            "implementation": "chewing.glass/squads.v4.propose@^1",
            "inputs": { "multisig": base58(&MULTISIG), "transactionIndex": "2", "transaction": {
                "interface": "chewing.glass/collectible.mint@^1",
                "implementation": "chewing.glass/metaplex.core.mint@^1",
                "inputs": inputs,
            } },
        }] })
    }

    fn signer_one() -> String {
        let transaction = transaction_address(&MULTISIG, 2).unwrap();

        base58(&ephemeral_signer_address(&transaction, 1).unwrap())
    }

    /// The asset is the new account. The owner is the vault, which signs by seeds, so the asset takes
    /// ephemeral signer 1.
    #[test]
    fn sets_a_left_out_new_account_to_the_ephemeral_signer_at_its_position() {
        let mut request = proposal(None);
        set_new_accounts(&catalog(), &mut request).unwrap();

        assert_eq!(request.pointer("/intents/0/inputs/transaction/inputs/asset"), Some(&json!(signer_one())));
    }

    #[test]
    fn keeps_the_ephemeral_signer_and_refuses_another_address() {
        let mut request = proposal(Some(&signer_one()));
        set_new_accounts(&catalog(), &mut request).unwrap();
        assert_eq!(request, proposal(Some(&signer_one())));

        let mut request = proposal(Some(&base58(&Address([9; 32]))));
        let refused = set_new_accounts(&catalog(), &mut request).unwrap_err();
        assert!(refused.contains("ephemeral signer 1"), "{refused}");
    }
}
