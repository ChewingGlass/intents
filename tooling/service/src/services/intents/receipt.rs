use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use intents_client::{json::from_base58, message::read_transaction, remote, WireMessage};
use intents_planner::{Instruction, Transaction};
use intents_spec::{AccountRole, Address};
use serde_json::Value;
use solana_signature::Signature;

use crate::{ErrorCode, Service, ServiceError};

pub(crate) async fn matches(
    service: &Service,
    plan: &Value,
    signature: &Signature,
    answer: &Value,
) -> Result<bool, ServiceError> {
    let encoded = answer.pointer("/transaction/0").and_then(Value::as_str).ok_or_else(bad_receipt)?;
    let wire = decode(encoded)?;
    let landed =
        read_transaction(&wire).map_err(|error| ServiceError::refused(ErrorCode::Landed, error.to_string()))?;
    if landed.signatures.first() != Some(&<[u8; 64]>::from(*signature)) {
        return Ok(false);
    }

    if let Some(expected) = plan.pointer("/transaction/messageBytes").and_then(Value::as_str) {
        return Ok(landed.message.bytes() == decode(expected)?);
    }

    let expected = CallerMessage::read(plan)?;
    let tables = crate::planning::lookup_tables(&service.chain, &landed.message.lookup_tables()).await?;
    let actual =
        landed.message.decode(&tables).map_err(|error| ServiceError::refused(ErrorCode::Landed, error.to_string()))?;

    Ok(expected.matches(&landed.message, &actual))
}

fn decode(encoded: &str) -> Result<Vec<u8>, ServiceError> {
    base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| bad_receipt())
}

fn bad_receipt() -> ServiceError {
    ServiceError::refused(ErrorCode::Landed, "the planned or landed transaction is malformed")
}

struct CallerMessage {
    payer: Address,
    signers: BTreeSet<[u8; 32]>,
    instructions: Vec<Instruction>,
}

impl CallerMessage {
    fn read(plan: &Value) -> Result<Self, ServiceError> {
        let instructions = plan.get("instructions").and_then(Value::as_array).ok_or_else(bad_receipt)?;
        let signers = plan.get("signers").and_then(Value::as_array).ok_or_else(bad_receipt)?;
        let signer = |entry: &Value| entry.get("address").and_then(Value::as_str).and_then(from_base58);
        let payer = signers
            .iter()
            .find(|entry| entry.get("role").and_then(Value::as_str) == Some("payer:fee"))
            .and_then(signer)
            .ok_or_else(bad_receipt)?;
        let signers = signers.iter().map(|entry| signer(entry).map(|key| key.0)).collect::<Option<_>>();
        let instructions = instructions
            .iter()
            .map(remote::instruction)
            .filter_map(|instruction| match instruction {
                Ok(instruction) if instruction.is_budget() => None,
                other => Some(other),
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            payer,
            signers: signers.ok_or_else(bad_receipt)?,
            instructions: effective_roles(instructions, payer),
        })
    }

    fn matches(&self, message: &WireMessage, transaction: &Transaction) -> bool {
        let signers = message.signers().into_iter().map(|key| key.0).collect::<BTreeSet<_>>();

        self.payer == transaction.fee_payer
            && self.signers == signers
            && self
                .instructions
                .iter()
                .eq(transaction.instructions.iter().filter(|instruction| !instruction.is_budget()))
    }
}

fn effective_roles(mut instructions: Vec<Instruction>, payer: Address) -> Vec<Instruction> {
    let mut roles = BTreeMap::from([(payer.0, AccountRole::WritableSigner)]);
    for meta in instructions.iter().flat_map(|instruction| &instruction.accounts) {
        roles.entry(meta.address.0).and_modify(|role| *role = role.union(meta.role)).or_insert(meta.role);
    }

    for meta in instructions.iter_mut().flat_map(|instruction| &mut instruction.accounts) {
        if let Some(role) = roles.get(&meta.address.0) {
            meta.role = *role;
        }
    }

    instructions
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use intents_client::{json::base58, Blockhash, MessageVersion};
    use intents_planner::{AccountMeta, Budget};

    use super::*;

    #[test]
    fn caller_compiled_receipts_require_the_exact_instruction_and_signer_set() {
        let fee_payer = Address([1; 32]);
        let owner = Address([2; 32]);
        let instruction = Instruction {
            program: Address([3; 32]),
            accounts: vec![AccountMeta { address: owner, role: AccountRole::ReadonlySigner }],
            data: vec![4],
        };
        let plan = json!({
            "instructions": [intents_client::json::instruction(&instruction)],
            "signers": [
                { "address": base58(&fee_payer), "role": "payer:fee" },
                { "address": base58(&owner), "role": "input:owner" },
            ],
        });
        let transaction = Transaction {
            fee_payer,
            instructions: vec![instruction],
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        };
        let expected = CallerMessage::read(&plan).unwrap();

        for version in [MessageVersion::Legacy, MessageVersion::V0, MessageVersion::V1] {
            let wire = WireMessage::compile(&transaction, Blockhash::default(), version, &[]).unwrap();
            assert!(expected.matches(&wire, &wire.decode(&[]).unwrap()));

            let wrong_payer = Transaction { fee_payer: Address([5; 32]), ..transaction.clone() };
            let wire = WireMessage::compile(&wrong_payer, Blockhash::default(), version, &[]).unwrap();
            assert!(!expected.matches(&wire, &wire.decode(&[]).unwrap()));
        }
    }
}
