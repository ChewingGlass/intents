//! A multisig that acts as a registry authority (`DESIGN.md`, 4.13). Its vault signs each registry
//! intent. The keypair proposes the intent nested in `multisig.propose`, and with `execute` approves
//! and executes it alone, which only a member who meets the threshold can.

use serde_json::{json, Map, Value};

use intents_client::json::{base58, from_base58};
use intents_spec::Address;

use crate::acting::Actor;
use crate::sync::RegistryIntent;

/// A multisig, with the vault that its `multisig.state` read names.
pub struct Multisig {
    pub address: Address,
    pub vault: Address,
}

impl Multisig {
    pub fn read(actor: &Actor<'_>, address: Address) -> Result<Self, String> {
        let inputs = [("multisig".to_owned(), Value::from(base58(&address)))].into_iter().collect();
        let state = actor.read("multisig.state", inputs)?;
        let vault = state.get("vault").and_then(Value::as_str).and_then(from_base58);

        Ok(Self { address, vault: vault.ok_or("the multisig's state names no vault")? })
    }
}

pub struct Proposer<'a> {
    pub actor: &'a Actor<'a>,
    pub multisig: Multisig,
    pub execute: bool,
}

impl Proposer<'_> {
    /// Proposes `intent` at the multisig's next index, with the vault as its signer. The vote's
    /// output intent is the proposed intent, which the vault pays for.
    pub fn propose(&self, intent: &RegistryIntent) -> Result<(), String> {
        let registry = self.actor.action(intent.interface)?;
        let vault = Value::from(base58(&self.multisig.vault));
        let mut inputs = intent.inputs.clone();
        inputs.insert(intent.signer.to_owned(), vault.clone());
        let stated =
            json!({ "interface": registry.interface, "implementation": registry.implementation, "inputs": inputs });

        let proposal = self
            .actor
            .intent(&self.actor.action("multisig.propose")?, self.inputs(&[("transaction", stated.clone())]))?;
        let index = proposal.pointer("/inputs/transactionIndex").cloned().ok_or("the proposal has no index")?;
        let sent = self.actor.send(proposal, &[], &[])?;
        println!("  proposed as transaction {index}: {}\n    {}", sent.signature, sent.message);

        if !self.execute {
            return Ok(());
        }

        let mut output_intent = stated;

        if let Some(fields) = output_intent.as_object_mut() {
            fields.insert("rentPayer".to_owned(), vault);
        }

        for vote in ["multisig.approve", "multisig.execute"] {
            let action = self.actor.action(vote)?;
            let intent = self.actor.intent(&action, self.inputs(&[("transactionIndex", index.clone())]))?;
            let sent = self.actor.send(intent, core::slice::from_ref(&output_intent), &[])?;
            println!("  {vote}: {}", sent.signature);
        }

        Ok(())
    }

    /// The member and the multisig, then `extra`.
    fn inputs(&self, extra: &[(&str, Value)]) -> Map<String, Value> {
        let member = base58(&self.actor.address());
        let fixed = [("member", Value::from(member)), ("multisig", Value::from(base58(&self.multisig.address)))];

        fixed.into_iter().chain(extra.iter().cloned()).map(|(name, value)| (name.to_owned(), value)).collect()
    }
}
