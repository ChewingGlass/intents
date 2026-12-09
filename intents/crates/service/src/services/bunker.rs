//! The wallet resolver supplies the bunker's authority from chain state.
//! Each step requests the authority's text signature. The service then builds the transaction.
//! Relay execution submits through the configured relay. Wallet execution returns the transaction for the fee payer.

use std::num::NonZeroU64;

use serde_json::{json, Value};

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker::{self, BunkerCall, BunkerState, TextSignature};
use sdp_intents_client::json::{base58, base64, from_base58, instruction};
use sdp_intents_client::message::WireMessage;
use sdp_intents_client::remote;
use sdp_intents_client::MessageVersion;
use sdp_intents_planner::{Instruction, Plan};
use sdp_intents_spec::Address;

use crate::error::ServiceError;
use crate::intents::progress::TextStep;
use crate::owner_signature::{OwnerKey, SignedText};
use crate::wallets::Execution;
use crate::Service;

/// The owner's bunker: its account, its vault, and each lane's nonce. Before `open` it has no
/// lanes, because `open` seeds the epoch with the newest slot hash.
pub async fn of(service: &Service, owner: &str) -> Result<Value, ServiceError> {
    let owner = address(Some(&json!(owner)), "owner")?;
    let addresses = bunker::addresses(&owner).map_err(refused)?;
    let lookup = bunker::wallet_lookup_address(&addresses.vault).map_err(refused)?;
    let found = service.chain.accounts(&[addresses.bunker, lookup], Freshness::Live).await?;
    let [account, lookup] = found.as_slice() else {
        return Err(refused("the RPC returned another account count"));
    };
    let nonces = account
        .as_ref()
        .map(|account| bunker::nonces(&account.data).ok_or_else(|| refused("the bunker's account is not a bunker")))
        .transpose()?;
    let lanes: Vec<Value> = nonces
        .iter()
        .flat_map(|nonces| {
            bunker::Lane::ALL
                .into_iter()
                .map(|lane| json!({ "lane": lane.get(), "nonce": nonces.lane_nonce(lane).text() }))
        })
        .collect();

    Ok(json!({
        "owner": base58(&owner),
        "bunker": base58(&addresses.bunker),
        "vault": base58(&addresses.vault),
        "book": base58(&sdp_intents_registry_client::labels_address(&addresses.vault, "").map_err(|error| refused(error.to_string()))?),
        "maxMessageAgeSeconds": account.as_ref().map(|account| bunker::bunker_maximum(&account.data).ok_or_else(|| refused("the bunker's message lifetime is invalid"))).transpose()?.unwrap_or(bunker::MessageAge::DEFAULT).seconds(),
        "opened": account.is_some(),
        "lanes": lanes,
        "epochNonce": nonces.map(|nonces| nonces.epoch_nonce().text()),
        "scope": account.as_ref().map(|account| scope_json(&account.data)).transpose()?,
        "walletRegistered": lookup.as_ref().is_some_and(|lookup| lookup.owner == bunker::BUNKER_PROGRAM
            && bunker::wallet_lookup_owner(&lookup.data) == Some(owner)),
        "relay": service.bunker_relay.as_ref().map(|relay| relay.quote()),
    }))
}

/// The scope's mode and its entries by name, in the bunker's key order.
fn scope_json(data: &[u8]) -> Result<Value, ServiceError> {
    let scope = bunker::StoredScope::parse(data).ok_or_else(|| refused("the bunker's scope does not parse"))?;
    let entries = scope
        .entries
        .iter()
        .map(|entry| entry.name().map(|name| json!({ "name": name, "kind": entry.kind })))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| refused("a scope entry's name is not UTF-8"))?;

    Ok(json!({ "mode": scope_mode_name(scope.mode), "entries": entries }))
}

pub(crate) fn scope_mode_name(mode: bunker::ScopeMode) -> &'static str {
    match mode {
        bunker::ScopeMode::Open => "open",
        bunker::ScopeMode::Scoped => "scoped",
        bunker::ScopeMode::NarrowOnly => "narrowOnly",
        bunker::ScopeMode::Frozen => "frozen",
    }
}

/// Bunker requests use the vault's book and fund rent from the vault unless another payer is explicit.
pub(crate) fn configure_request(
    request: &mut crate::requests::plan::PlanRequest,
    owner: &Address,
    maximum: bunker::MessageAge,
) -> Result<(), ServiceError> {
    let vault = bunker::addresses(owner).map_err(refused)?.vault;
    let book = sdp_intents_registry_client::labels_address(&vault, "").map_err(|error| refused(error.to_string()))?;
    let options = request.options.get_or_insert_default();
    // The default leaves room for a text to start `CLOCK_SKEW_SECONDS` early, or half the
    // maximum when that is shorter, so the default is never zero.
    let seconds = u64::from(maximum.seconds());
    let default = seconds.saturating_sub(bunker::CLOCK_SKEW_SECONDS.min(seconds / 2));
    let age = options.valid_for_seconds.get_or_insert(crate::requests::plan::JsonInteger::Number(default));
    if age.number()? > seconds {
        return Err(refused("validForSeconds exceeds the wallet's maximum message lifetime"));
    }

    request.labels.get_or_insert_with(|| base58(&book));
    request.payers.get_or_insert_default().rent.get_or_insert_with(|| base58(&vault));

    Ok(())
}

/// The text that the owner signs for `plan`, whose signer input is the vault of the owner's bunker,
/// and the bunker's call that runs it. The text states the cluster that `request` names, or the
/// service's cluster, which the bunker program's build names.
pub(crate) async fn text_step(
    service: &Service,
    plan: &Plan,
    signer: &crate::wallets::Signer,
    request: &crate::requests::plan::PlanRequest,
) -> Result<TextStep, ServiceError> {
    let owner = signer.owner();
    let addresses = bunker::addresses(owner).map_err(refused)?;
    let issued_at = now(service).await?.saturating_sub(bunker::CLOCK_SKEW_SECONDS);
    let nonce = signer.nonces().lane_nonce(signer.lane());
    let cluster = request.cluster.as_deref().unwrap_or(&service.cluster);
    let state = BunkerState {
        owner,
        owner_kind: signer.owner_key().kind(),
        nonces: Some(signer.nonces()),
        lane: signer.lane(),
        cluster,
        issued_at,
        maximum: signer.maximum(),
    };
    let relay = match signer.execution() {
        crate::wallets::Execution::Wallet => None,
        crate::wallets::Execution::Relay { .. } => {
            Some(service.bunker_relay.as_ref().ok_or_else(|| refused("the selected relay is unavailable"))?)
        }
    };
    let fee = relay.map(|relay| relay.fee());
    if let Some(relay) = relay {
        if plan.transaction.fee_payer != relay.payer() {
            return Err(refused("a relayed bunker plan names Kora's signer as payers.fee"));
        }
    }
    let tokens = match fee {
        Some(fee) if fee.mint != Address([0; 32]) => {
            let mint = service
                .chain
                .accounts(&[fee.mint], Freshness::Live)
                .await?
                .into_iter()
                .next()
                .flatten()
                .ok_or_else(|| refused("the relay fee mint does not exist"))?;
            let ata = |owner: &Address| {
                sdp_intents_engine::associated_token_account(owner, &fee.mint, &mint.owner)
                    .ok_or_else(|| refused("the relay fee has no associated token account"))
            };
            Some(bunker::RelayTokenAccounts {
                source: ata(&addresses.vault)?,
                destination: ata(&fee.recipient)?,
                token_program: mint.owner,
            })
        }
        _ => None,
    };
    let call = BunkerCall::from_plan_with_fee(plan, &state, fee.as_ref(), tokens.as_ref()).map_err(refused)?;
    let call = match relay {
        Some(relay) => relay_priced(plan, &state, relay, call, tokens.as_ref())?,
        None => call,
    };

    let review = review_message(&call, &plan.transaction.fee_payer)?;
    Ok(TextStep {
        step: json!({
            "signer": base58(owner),
            "text": call.text,
            "reviewMessage": review,
            "bunker": { "account": base58(&addresses.bunker), "vault": base58(&addresses.vault), "lane": nonce.lane.get(), "nonce": nonce.text() },
            "display": plan.intents.iter().map(|intent| intent.display.clone()).collect::<Vec<_>>(),
            "guarantees": plan.intents.iter().map(|intent| intent.guarantees.clone()).collect::<Vec<_>>(),
            "keptOutputs": plan
                .intents
                .iter()
                .flat_map(|intent| &intent.kept_outputs)
                .map(|kept| json!({ "name": kept.name, "kind": kept.kind, "value": kept.value }))
                .collect::<Vec<_>>(),
        }),
        call: call_json(&call),
        expires_at: call.expires_at,
    })
}

/// The call at the relay's fee for each signature of its transactions: the fee payer's, each new
/// signer's, and the signature buffer write's when the execute does not fit one transaction. The
/// fee's amount does not change the size of the execute, so the placement holds at the new fee.
fn relay_priced(
    plan: &Plan,
    state: &BunkerState<'_>,
    relay: &crate::kora::KoraRelay,
    call: BunkerCall,
    tokens: Option<&bunker::RelayTokenAccounts>,
) -> Result<BunkerCall, ServiceError> {
    let buffer_writes: u64 =
        match bunker::signature_placement(&call, state.owner_kind, &relay.payer()).map_err(refused)? {
            bunker::SignaturePlacement::Args => 0,
            bunker::SignaturePlacement::Buffer => 1,
        };
    let new_signers = u64::try_from(call.new_signers.len()).ok();
    let signatures =
        new_signers.and_then(|count| count.checked_add(1)).and_then(|count| count.checked_add(buffer_writes));
    let signatures = signatures.and_then(NonZeroU64::new).ok_or_else(|| refused("too many new signers"))?;
    if signatures.get() == 1 {
        return Ok(call);
    }

    let fee = relay.fee_for(signatures)?;

    BunkerCall::from_plan_with_fee(plan, state, Some(&fee), tokens).map_err(refused)
}

fn review_message(call: &BunkerCall, fee_payer: &Address) -> Result<String, ServiceError> {
    let transaction = bunker::signed_transaction(call, &TextSignature::unsigned(), fee_payer).map_err(refused)?;
    let message = WireMessage::compile(&transaction, Default::default(), MessageVersion::V1, &[])
        .map_err(|error| refused(error.to_string()))?;

    Ok(base64(message.bytes()))
}

/// The transaction that runs a signed text, for the fee payer to sign and send.
pub(crate) struct SignedStep {
    pub json: Value,
    pub last_valid_block_height: u64,
}

/// The bunker verifies the text signature over the text that the registry renders from the compact
/// invocation. The payer signs only the outer transaction. An execute that does not fit one
/// transaction with its signature reads it from a buffer, which `signatureBuffer` writes first.
pub(crate) async fn signed_step(
    service: &Service,
    text: &TextStep,
    owner: &OwnerKey,
    signed: &SignedText,
    fee_payer: &str,
    execution: Execution,
) -> Result<SignedStep, ServiceError> {
    let fee_payer = address(Some(&json!(fee_payer)), "payers.fee")?;
    let call = call_of(&text.call)?;
    let signature = signed
        .verified(owner, &call.text, "the signature is not the owner's signature of the text")
        .map_err(refused)?;
    let transactions = bunker::signed_transactions(&call, &signature, &fee_payer).map_err(refused)?;
    let recent = execution.recent_blockhash(&service.chain).await?;
    let compile = |transaction: &sdp_intents_planner::Transaction| {
        WireMessage::compile(transaction, recent.blockhash, MessageVersion::V1, &[])
            .map_err(|error| refused(error.to_string()))
    };
    let message = compile(&transactions.execute)?;
    let buffer = transactions.signature_buffer.as_ref().map(compile).transpose()?;
    let wire = |message: &WireMessage| {
        json!({
            "version": message.version().json(),
            "messageBytes": base64(message.bytes()),
            "lastValidBlockHeight": recent.last_valid_block_height.to_string(),
            "presigned": [],
        })
    };
    let fee_payer_signer = json!({ "address": base58(&fee_payer), "role": "payer:fee" });
    let new_signers = call
        .new_signers
        .iter()
        .map(|new| json!({ "address": base58(&new.address), "role": format!("input:{}", new.input) }));
    let signers: Vec<Value> = [fee_payer_signer].into_iter().chain(new_signers).collect();

    Ok(SignedStep {
        json: json!({
            "message": call.text,
            "transaction": wire(&message),
            "signatureBuffer": buffer.as_ref().map(wire),
            "signers": signers,
            "checkedBy": "bunker",
        }),
        last_valid_block_height: recent.last_valid_block_height,
    })
}

fn call_json(call: &BunkerCall) -> Value {
    json!({
        "text": call.text,
        "expiresAt": call.expires_at.to_string(),
        "computeUnitLimit": call.compute_unit_limit,
        "loadedAccountsDataSizeLimit": call.loaded_accounts_data_size_limit,
        "instructions": call.instructions.iter().map(instruction).collect::<Vec<_>>(),
        "newSigners": call.new_signers.iter().map(|new| json!({ "address": base58(&new.address), "input": new.input })).collect::<Vec<_>>(),
    })
}

fn call_of(value: &Value) -> Result<BunkerCall, ServiceError> {
    let bad = || ServiceError::invalid_request("`call` is not a call that `prepare` answered");
    let number = |key: &str| value.get(key).and_then(Value::as_u64).and_then(|number| u32::try_from(number).ok());
    let instructions = value.get("instructions").and_then(Value::as_array).ok_or_else(bad)?;
    let new_signer = |value: &Value| {
        Some(bunker::NewSigner {
            address: value.get("address").and_then(Value::as_str).and_then(from_base58)?,
            input: value.get("input").and_then(Value::as_str)?.to_owned(),
        })
    };
    let new_signers = value.get("newSigners").and_then(Value::as_array).ok_or_else(bad)?;

    Ok(BunkerCall {
        text: value.get("text").and_then(Value::as_str).ok_or_else(bad)?.to_owned(),
        expires_at: value
            .get("expiresAt")
            .and_then(Value::as_str)
            .and_then(|text| text.parse().ok())
            .ok_or_else(bad)?,
        compute_unit_limit: number("computeUnitLimit").ok_or_else(bad)?,
        loaded_accounts_data_size_limit: number("loadedAccountsDataSizeLimit").ok_or_else(bad)?,
        instructions: instructions.iter().map(instruction_of).collect::<Option<Vec<_>>>().ok_or_else(bad)?,
        new_signers: new_signers.iter().map(new_signer).collect::<Option<Vec<_>>>().ok_or_else(bad)?,
    })
}

/// An instruction in the shape that [`instruction`] writes.
pub(crate) fn instruction_of(value: &Value) -> Option<Instruction> {
    remote::instruction(value).ok()
}

fn address(value: Option<&Value>, name: &str) -> Result<Address, ServiceError> {
    value
        .and_then(Value::as_str)
        .and_then(from_base58)
        .ok_or_else(|| ServiceError::invalid_request(format!("`{name}` is not a base58 address")))
}

fn refused(message: impl Into<String>) -> ServiceError {
    ServiceError::refused("bunker", message)
}

pub(crate) async fn now(service: &Service) -> Result<u64, ServiceError> {
    let clock =
        Address(solana_address::Address::from_str_const("SysvarC1ock11111111111111111111111111111111").to_bytes());
    let accounts = service.chain.accounts(&[clock], Freshness::Live).await?;
    let bytes = accounts
        .first()
        .and_then(Option::as_ref)
        .and_then(|clock| clock.data.get(32..40))
        .and_then(|bytes| bytes.first_chunk::<8>())
        .ok_or_else(|| refused("the Clock sysvar is invalid"))?;

    u64::try_from(i64::from_le_bytes(*bytes)).map_err(|_| refused("the Clock sysvar time is invalid"))
}

#[cfg(test)]
mod tests {
    use solana_keypair::Keypair;
    use solana_signer::Signer as _;

    use sdp_intents_planner::AccountMeta;
    use sdp_intents_spec::AccountRole;

    use super::*;

    fn address(keypair: &Keypair) -> Address {
        Address(keypair.pubkey().to_bytes())
    }

    /// A bunker execute that `fee_payer` and `signer` sign, with the new signers that the call names.
    fn text_step(fee_payer: &Address, signer: &Address, new_signers: Vec<bunker::NewSigner>) -> TextStep {
        let accounts =
            [fee_payer, signer].map(|address| AccountMeta { address: *address, role: AccountRole::WritableSigner });
        let call = BunkerCall {
            text: "launch".to_owned(),
            instructions: vec![Instruction {
                program: bunker::BUNKER_PROGRAM,
                accounts: accounts.to_vec(),
                data: vec![1],
            }],
            expires_at: 0,
            compute_unit_limit: 400_000,
            loaded_accounts_data_size_limit: 1_000_000,
            new_signers,
        };

        TextStep { step: Value::Null, call: call_json(&call), expires_at: 0 }
    }

    /// The step names the fee payer and the new mint with their roles. The client signs only for the
    /// mint, whose key it generated.
    #[tokio::test]
    async fn the_signed_step_names_each_new_signer_by_its_input() {
        let service = crate::tests::service_with(Default::default());
        let (owner, fee_payer, mint) = (Keypair::new(), Keypair::new(), Keypair::new());
        let new_signer = bunker::NewSigner { address: address(&mint), input: "mint".to_owned() };
        let text = text_step(&address(&fee_payer), &address(&mint), vec![new_signer]);
        let signature = bs58::encode(owner.sign_message(b"launch").as_ref()).into_string();
        let signature = SignedText::read(&signature, None).unwrap();

        let signed = signed_step(
            &service,
            &text,
            &OwnerKey::Ed25519(address(&owner)),
            &signature,
            &base58(&address(&fee_payer)),
            Execution::Wallet,
        )
        .await
        .unwrap();

        assert_eq!(
            signed.json["signers"],
            json!([
                { "address": base58(&address(&fee_payer)), "role": "payer:fee" },
                { "address": base58(&address(&mint)), "role": "input:mint" },
            ])
        );
        assert_eq!(signed.json["transaction"]["presigned"], json!([]));
    }

    /// A call whose instructions need a key that it names as no new signer is refused.
    #[tokio::test]
    async fn a_call_refuses_a_signer_that_it_does_not_name() {
        let service = crate::tests::service_with(Default::default());
        let (owner, fee_payer, other) = (Keypair::new(), Keypair::new(), Keypair::new());
        let text = text_step(&address(&fee_payer), &address(&other), Vec::new());
        let signature = bs58::encode(owner.sign_message(b"launch").as_ref()).into_string();
        let signature = SignedText::read(&signature, None).unwrap();

        let refused = signed_step(
            &service,
            &text,
            &OwnerKey::Ed25519(address(&owner)),
            &signature,
            &base58(&address(&fee_payer)),
            Execution::Wallet,
        )
        .await;

        assert!(refused.is_err());
    }
}
