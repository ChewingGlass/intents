//! The local Kora relay for Vector wallets. Kora's paid path accepts SPL payments, so the gateway
//! admits only a Vector relay transaction that pays the exact SOL quote onchain, then asks a
//! free-priced Kora to sign. The gateway holds no signing key.

use std::num::NonZeroU64;
use std::time::Duration;

use base64::Engine as _;
use serde_json::{json, Value};
use solana_signature::Signature;
use solana_transaction::versioned::VersionedTransaction;

use intents_chain::Freshness;
use intents_check_call::vector::{signature_buffer, HeldSignature, ML_DSA_44_SIGNATURE};
use intents_client::json::{base58, base64, from_base58};
use intents_client::message::{read_transaction, WireMessage};
use intents_planner::{Account, AccountMap, FixedMessage, Simulation, SimulationResult, Transaction};
use intents_spec::Address;

use crate::refusal_text::{is_out_of_scope, refusal_text};
use crate::ServiceError;

pub struct KoraRelay {
    client: reqwest::Client,
    endpoint: String,
    api_key: Option<String>,
    payer: Address,
    price: RelayPrice,
}

/// What the relay charges for each signature of a message, and where the wallet pays it. The System
/// program address names SOL, and any other address names a token mint.
#[derive(Clone, Copy)]
pub(crate) struct RelayPrice {
    pub mint: Address,
    pub per_signature: SignaturePrice,
    pub recipient: Address,
}

/// Base units for each signature. The network charges the fee payer for each one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SignaturePrice(NonZeroU64);

impl SignaturePrice {
    /// The fee of a message that Kora and `co_signers` other keys sign.
    pub(crate) fn fee(self, co_signers: usize) -> Result<NonZeroU64, ServiceError> {
        if co_signers > MAX_CO_SIGNERS {
            return Err(refused("a relay admits one new key beside Kora"));
        }

        u64::try_from(co_signers)
            .ok()
            .and_then(|co_signers| NonZeroU64::MIN.checked_add(co_signers))
            .and_then(|signatures| self.0.checked_mul(signatures))
            .ok_or_else(|| refused("the relay fee is too large"))
    }
}

/// The most keys that sign a relay beside Kora, such as the key of a new mint. `max_signatures` of
/// `devnet/kora.toml` is this count and Kora.
const MAX_CO_SIGNERS: usize = 1;

/// A key that signs the relayed message beside Kora, with its signature.
#[derive(Clone, Copy)]
pub(crate) struct CoSignature {
    pub address: Address,
    pub signature: [u8; 64],
}

/// A message that Kora signs first, and the accounts that its transaction writes.
struct AdmittedRelay<'a> {
    message: &'a WireMessage,
    /// One per signer of the message, in its order. Kora's own is empty until Kora signs.
    signatures: Vec<Signature>,
    written: Vec<Address>,
}

impl<'a> AdmittedRelay<'a> {
    fn sponsored(
        message: &'a WireMessage,
        payer: Address,
        written: Vec<Address>,
        co_signatures: &[CoSignature],
    ) -> Result<Self, ServiceError> {
        Ok(Self { message, signatures: signatures_beside(message, payer, co_signatures)?, written })
    }
}

/// Kora signs first, as the fee payer. Every other signer needs exactly one valid signature of the
/// message from `co_signatures`, and `co_signatures` names no other key.
fn signatures_beside(
    message: &WireMessage,
    payer: Address,
    co_signatures: &[CoSignature],
) -> Result<Vec<Signature>, ServiceError> {
    let signers = message.signers();
    let Some((first, others)) = signers.split_first() else {
        return Err(refused("the message has no signer"));
    };
    if *first != payer {
        return Err(refused("Kora must sign first, as the fee payer"));
    }

    if co_signatures.len() != others.len() {
        return Err(refused("each signer beside Kora needs one signature"));
    }

    let co_signature = |signer: &Address| {
        let found = co_signatures
            .iter()
            .find(|co| co.address == *signer)
            .ok_or_else(|| refused("a signer beside Kora has no signature"))?;
        let signature = Signature::from(found.signature);
        if !signature.verify(&signer.0, message.bytes()) {
            return Err(refused("a co-signature does not sign this message"));
        }

        Ok(signature)
    };

    std::iter::once(Ok(Signature::default())).chain(others.iter().map(co_signature)).collect()
}

/// A co-signature as a request names it: a base58 address and a base58 Ed25519 signature.
pub(crate) fn co_signature(address: &str, signature: &str) -> Result<CoSignature, ServiceError> {
    let invalid = || ServiceError::invalid_request("a signature is an address and a base58 Ed25519 signature");
    let address = from_base58(address).ok_or_else(invalid)?;
    let signature = bs58::decode(signature).into_vec().ok().and_then(|bytes| bytes.try_into().ok());

    Ok(CoSignature { address, signature: signature.ok_or_else(invalid)? })
}

impl KoraRelay {
    pub async fn connect(
        endpoint: &str,
        api_key: Option<String>,
        mint: Address,
        per_signature: NonZeroU64,
    ) -> Result<Self, ServiceError> {
        let url = reqwest::Url::parse(endpoint).map_err(failed)?;
        if url.scheme() != "http" || !matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) {
            return Err(refused("local Kora needs a loopback HTTP URL and a nonzero fee"));
        }
        let client = http_client()?;
        let answer = call(&client, endpoint, api_key.as_deref(), "getPayerSigner", json!({})).await?;
        let payer = address(answer.get("signer_address"))?;
        let recipient = answer.get("payment_address").map(|value| address(Some(value))).transpose()?.unwrap_or(payer);

        let price = RelayPrice { mint, per_signature: SignaturePrice(per_signature), recipient };

        Ok(Self { client, endpoint: endpoint.to_owned(), api_key, payer, price })
    }

    /// A relay that states a price and answers no request.
    #[cfg(test)]
    pub(crate) fn unreachable(payer: Address, per_signature: NonZeroU64) -> Self {
        let price =
            RelayPrice { mint: Address([0; 32]), per_signature: SignaturePrice(per_signature), recipient: payer };

        Self { client: http_client().unwrap(), endpoint: "http://127.0.0.1:0".to_owned(), api_key: None, payer, price }
    }

    pub fn payer(&self) -> Address {
        self.payer
    }

    pub(crate) fn price(&self) -> RelayPrice {
        self.price
    }

    async fn sign(&self, admitted: &AdmittedRelay<'_>) -> Result<VersionedTransaction, ServiceError> {
        let message = admitted.message;
        let unsigned =
            VersionedTransaction { message: message.solana().clone(), signatures: admitted.signatures.clone() };
        let wire = wincode::serialize(&unsigned).map_err(failed)?;
        let answer = call(
            &self.client,
            &self.endpoint,
            self.api_key.as_deref(),
            "signTransaction",
            json!({ "transaction": base64(&wire), "signer_key": base58(&self.payer), "sig_verify": false }),
        )
        .await?;
        let signed = from_base64(
            answer
                .get("signed_transaction")
                .and_then(Value::as_str)
                .ok_or_else(|| failed("Kora answered no signed transaction"))?,
        )
        .map_err(failed)?;
        let parsed = read_transaction(&signed)?;
        let Some((kora, co_signed)) = parsed.signatures.split_first() else {
            return Err(failed("Kora answered no signature"));
        };
        let co_signed_unchanged =
            co_signed.iter().map(|bytes| Signature::from(*bytes)).eq(admitted.signatures.iter().skip(1).copied());
        if parsed.message.bytes() != message.bytes()
            || !co_signed_unchanged
            || !Signature::from(*kora).verify(&self.payer.0, message.bytes())
        {
            return Err(failed("Kora changed the transaction or answered an invalid fee-payer signature"));
        }

        wincode::deserialize(&signed).map_err(failed)
    }
}

/// Kora signs, the service sends, and the answer waits until the RPC serves what the transaction wrote.
async fn send(
    service: &crate::Service,
    relay: &KoraRelay,
    admitted: &AdmittedRelay<'_>,
) -> Result<String, ServiceError> {
    let signed = match relay.sign(admitted).await {
        Err(refusal) if failed_in_simulation(&refusal) => {
            return Err(explained(service, admitted.message, refusal).await);
        }
        signed => signed?,
    };
    let signature = service.chain.send(&signed).await?.to_string();
    service
        .chain
        .accounts(&admitted.written, Freshness::Uncached)
        .await
        .map_err(|error| ServiceError::confirmed_read(&signature, error))?;

    Ok(signature)
}

fn failed_in_simulation(refusal: &ServiceError) -> bool {
    refusal.message.contains("Transaction simulation failed") && !names_unknown_blockhash(refusal)
}

/// Kora's refusal names an instruction and a code, and holds no logs. The service simulates the same
/// message for the logs. The refusal of Kora stays when that simulation does not fail.
async fn explained(service: &crate::Service, message: &WireMessage, refusal: ServiceError) -> ServiceError {
    let Ok(transaction) = message.decode(&[]) else {
        return refusal;
    };
    let fixed = FixedMessage { bytes: message.bytes().to_vec(), lookup_tables: Vec::new() };
    let simulation = Simulation { transaction, observe: Vec::new(), fixed: Some(fixed), state: Vec::new() };

    match service.chain.simulate(&simulation, &AccountMap::default()).await {
        Ok(SimulationResult { error: Some(_), logs, .. }) => with_logs(refusal, &logs),
        _ => refusal,
    }
}

fn with_logs(refusal: ServiceError, logs: &[String]) -> ServiceError {
    if is_out_of_scope(logs) {
        return ServiceError::out_of_scope(logs);
    }

    ServiceError { message: refusal_text(logs).unwrap_or(refusal.message), details: json!({ "logs": logs }), ..refusal }
}

async fn call(
    client: &reqwest::Client,
    endpoint: &str,
    key: Option<&str>,
    method: &str,
    params: Value,
) -> Result<Value, ServiceError> {
    let mut request =
        client.post(endpoint).json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }));
    if let Some(key) = key {
        request = request.header("x-api-key", key);
    }
    let response = request.send().await.map_err(failed)?.error_for_status().map_err(failed)?;
    let answer = read_answer(response).await?;
    if let Some(error) = answer.get("error") {
        return Err(rpc_refusal(error));
    }

    answer.get("result").cloned().ok_or_else(|| failed("Kora answered no result"))
}

fn address(value: Option<&Value>) -> Result<Address, ServiceError> {
    let text = value.and_then(Value::as_str).ok_or_else(|| failed("Kora answered no address"))?;
    from_base58(text).ok_or_else(|| failed("Kora answered an invalid address"))
}

pub(crate) fn from_base64(text: &str) -> Result<Vec<u8>, base64::DecodeError> {
    base64::engine::general_purpose::STANDARD.decode(text)
}

#[allow(
    clippy::disallowed_methods,
    reason = "Kora uses operator configuration and authentication; responses are capped"
)]
fn http_client() -> Result<reqwest::Client, ServiceError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(45))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(failed)
}

async fn read_answer(mut response: reqwest::Response) -> Result<Value, ServiceError> {
    const MAX_BYTES: usize = 32 * 1024;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        if bytes.len().saturating_add(chunk.len()) > MAX_BYTES {
            return Err(failed("Kora's response exceeds 32 KiB"));
        }

        bytes.extend_from_slice(&chunk);
    }

    serde_json::from_slice(&bytes).map_err(failed)
}

fn refused(message: impl ToString) -> ServiceError {
    ServiceError::refused("relay", message.to_string())
}
fn failed(message: impl ToString) -> ServiceError {
    ServiceError::refused("kora", message.to_string())
}

/// A JSON-RPC error of Kora, without the JSON around its message.
fn rpc_refusal(error: &Value) -> ServiceError {
    match error.get("message").and_then(Value::as_str) {
        Some(message) => {
            let reason = policy_reason(message).unwrap_or_else(|| message.to_owned());

            failed(format!("The relay refused the transaction: {reason}"))
        }
        None => failed("The relay refused the transaction and gave no reason."),
    }
}

/// The two rules of Kora for Token-2022 mints that a valid plan can break, in plain words. Kora
/// reads each mint from the chain, so it does not find one that the same transaction creates.
fn policy_reason(message: &str) -> Option<String> {
    if let Some((_, mint)) = message.split_once("Mutable transfer-hook authority found on mint account ") {
        return Some(format!(
            "the issuer of the token {mint} can add a program to its transfers later, and the relay does not pay for such a token."
        ));
    }

    let account = message.strip_prefix("Account ")?.strip_suffix(" not found")?;

    Some(format!(
        "it uses the account {account}, which does not exist yet. The relay cannot check a token that the same transaction creates."
    ))
}

/// Whether Kora refused a transaction because its node does not know the blockhash.
pub(crate) fn names_unknown_blockhash(error: &ServiceError) -> bool {
    let message = error.message.to_ascii_lowercase();

    message.contains("blockhashnotfound") || message.contains("blockhash not found")
}

/// Kora pays for a Vector relay that its signers beside Kora signed in `co_signatures`. An ML-DSA-44
/// `Verify` that reads a signature buffer needs `signature_writer`, the key that wrote the buffer.
pub(crate) async fn submit_vector(
    service: &crate::Service,
    message: &WireMessage,
    programs: intents_check_call::vector::VectorPrograms,
    co_signatures: &[CoSignature],
    signature_writer: Option<Address>,
) -> Result<String, ServiceError> {
    let relay = service.relay.as_ref().ok_or_else(|| refused("no local Kora is configured"))?;
    let quote = Quote { payer: relay.payer, price: relay.price, programs };
    let admitted = admit_vector(message, &quote, co_signatures)?;
    let transaction = message.decode(&[])?;
    let slot = match transaction.instructions.iter().find(|ix| !ix.is_budget()) {
        Some(verify) if verify.program == programs.mldsa44 => HeldSignature::buffer_slot(&transaction),
        _ => None,
    };
    let slot_account = match slot {
        Some(address) => service.chain.accounts(&[address], Freshness::Uncached).await?.into_iter().next().flatten(),
        None => None,
    };
    let buffer = BufferCheck { quote: &quote, slot, slot_account: slot_account.as_ref(), writer: signature_writer };
    buffer.admit(&transaction)?;

    send(service, relay, &admitted).await
}

/// The account at the buffer slot of an ML-DSA-44 `Verify`, as the chain holds it, and the writer
/// that the request names.
struct BufferCheck<'a> {
    quote: &'a Quote,
    slot: Option<Address>,
    slot_account: Option<&'a Account>,
    writer: Option<Address>,
}

impl BufferCheck<'_> {
    /// The verifier reads the signature from a buffer when it owns a 2,420-byte account at the slot.
    /// The gateway admits only the buffer of the named writer, and never one of Kora. Any other
    /// writer can close or rewrite its buffer before the transaction lands.
    fn admit(&self, transaction: &Transaction) -> Result<(), ServiceError> {
        let verifier = self.quote.programs.mldsa44;
        let calls_mldsa44 =
            transaction.instructions.iter().find(|ix| !ix.is_budget()).map(|ix| ix.program) == Some(verifier);
        let buffered = calls_mldsa44
            && self
                .slot_account
                .is_some_and(|account| account.owner == verifier && account.data.len() == ML_DSA_44_SIGNATURE);
        match (buffered, self.writer, self.slot) {
            (false, None, _) => Ok(()),
            (false, Some(_), _) => Err(refused("the Verify reads no signature buffer, so the relay names no writer")),
            (true, None, _) => Err(refused("a Verify that reads a signature buffer needs the writer of the buffer")),
            (true, Some(writer), _) if writer == self.quote.payer => {
                Err(refused("Kora never writes a signature buffer"))
            }
            (true, Some(writer), Some(slot)) if signature_buffer(&verifier, &writer).map_err(refused)? == slot => {
                Ok(())
            }
            (true, Some(_), _) => Err(refused("the Verify reads the signature buffer of another writer")),
        }
    }
}

/// What Kora charges for a relay, and the programs that the relay calls.
struct Quote {
    payer: Address,
    price: RelayPrice,
    programs: intents_check_call::vector::VectorPrograms,
}

/// Admits a Vector relay that pays its payer for each signature and charges no priority fee. Kora signs
/// first, and each other signer has its signature in `co_signatures`.
fn admit_vector<'a>(
    message: &'a WireMessage,
    quote: &Quote,
    co_signatures: &[CoSignature],
) -> Result<AdmittedRelay<'a>, ServiceError> {
    let Quote { payer, price, programs } = *quote;
    message.check_size()?;
    let transaction = message.decode(&[])?;
    let amount = intents_check_call::relay_payer::vector_fee(&transaction, programs, &payer).map_err(refused)?;
    let fee = price.per_signature.fee(message.signers().len().saturating_sub(1))?;
    if price.mint != Address::default() || price.recipient != payer || amount != fee.get() {
        return Err(refused("the Vector relay payment differs from the quote"));
    }

    let written = transaction
        .instructions
        .iter()
        .flat_map(|ix| &ix.accounts)
        .filter(|meta| meta.role.writable())
        .map(|meta| meta.address)
        .collect();

    AdmittedRelay::sponsored(message, payer, written, co_signatures)
}

#[cfg(test)]
mod tests {
    use intents_check_call::relay_fixture::{transfer, RelayFixture};
    use intents_check_call::relay_payer::RELAY_BUDGET;
    use intents_client::MessageVersion;
    use intents_planner::{AccountMeta, Budget, Instruction, Transaction};
    use intents_spec::AccountRole;

    use crate::failed_program::fixtures::{under_registry, SQUADS, STALE_PROPOSAL};

    use super::*;

    const PAYER: Address = Address([1; 32]);
    const AMOUNT: u64 = 5_000;

    fn relay() -> RelayFixture {
        RelayFixture::new(PAYER, AMOUNT)
    }

    /// A relay that pays for Kora's signature and one more.
    fn relay_for_two() -> RelayFixture {
        RelayFixture::new(PAYER, 2 * AMOUNT)
    }

    fn per_signature(amount: u64) -> SignaturePrice {
        SignaturePrice(NonZeroU64::new(amount).unwrap())
    }

    fn price() -> RelayPrice {
        RelayPrice { mint: Address::default(), per_signature: per_signature(AMOUNT), recipient: PAYER }
    }

    fn message(transaction: &Transaction) -> WireMessage {
        WireMessage::compile(transaction, Default::default(), MessageVersion::V1, &[]).unwrap()
    }

    #[test]
    fn an_unknown_blockhash_is_told_apart_from_other_refusals() {
        let simulation =
            rpc_refusal(&json!({ "code": -32603, "message": "Transaction simulation failed: BlockhashNotFound" }));

        assert!(names_unknown_blockhash(&simulation));
        assert!(!failed_in_simulation(&simulation));
        assert!(names_unknown_blockhash(&failed("RPC error: Blockhash not found")));
        assert!(!names_unknown_blockhash(&failed("insufficient funds for fee")));
    }

    fn kora_simulation_failure() -> ServiceError {
        rpc_refusal(&json!({
            "code": -32000,
            "message": "Invalid transaction: Transaction simulation failed: Error processing Instruction 1: custom program error: 0x1777",
            "data": { "error_type": "InvalidTransaction" },
        }))
    }

    #[test]
    fn a_refusal_of_kora_shows_its_message_and_no_json() {
        let refusal = kora_simulation_failure();

        assert!(failed_in_simulation(&refusal));
        assert_eq!(refusal.code, "kora");
        assert_eq!(
            refusal.message,
            "The relay refused the transaction: Invalid transaction: Transaction simulation failed: Error processing Instruction 1: custom program error: 0x1777"
        );
        assert_eq!(rpc_refusal(&json!({ "code": 1 })).message, "The relay refused the transaction and gave no reason.");
    }

    #[test]
    fn a_token_rule_of_kora_gets_plain_words() {
        let refused = |message: &str| rpc_refusal(&json!({ "message": message })).message;

        assert_eq!(
            refused("Validation error: Mutable transfer-hook authority found on mint account Mint1"),
            "The relay refused the transaction: the issuer of the token Mint1 can add a program to its transfers later, and the relay does not pay for such a token."
        );
        assert_eq!(
            refused("Account Mint2 not found"),
            "The relay refused the transaction: it uses the account Mint2, which does not exist yet. The relay cannot check a token that the same transaction creates."
        );
    }

    #[test]
    fn the_logs_name_the_program_behind_a_refusal_of_kora() {
        let logs = under_registry(SQUADS, &[STALE_PROPOSAL], "custom program error: 0x1777");

        let named = with_logs(kora_simulation_failure(), &logs);
        assert_eq!(named.code, "kora");
        assert_eq!(named.message, "Squads refused the plan: Proposal is stale (StaleProposal).");
        assert_eq!(named.details, json!({ "logs": logs }));

        let unnamed = with_logs(kora_simulation_failure(), &["Log truncated".to_owned()]);
        assert_eq!(unnamed.message, kora_simulation_failure().message);
    }

    /// The refusal of the gateway, or `None` when it admits `message` at `price`.
    fn refusal_at(message: &WireMessage, price: RelayPrice) -> Option<String> {
        refusal_signed(message, price, &[])
    }

    fn refusal_signed(message: &WireMessage, price: RelayPrice, co_signatures: &[CoSignature]) -> Option<String> {
        let quote = Quote { payer: PAYER, price, programs: relay().programs };

        admit_vector(message, &quote, co_signatures).err().map(|error| error.message)
    }

    const UNSIGNED: &str = "each signer beside Kora needs one signature";

    fn refusal(transaction: &Transaction) -> Option<String> {
        refusal_at(&message(transaction), price())
    }

    fn differs() -> Option<String> {
        Some("the Vector relay payment differs from the quote".to_owned())
    }

    #[test]
    fn admits_only_the_exact_quote() {
        let message = message(&relay().transaction().unwrap());
        assert_eq!(refusal_at(&message, price()), None);

        let higher = RelayPrice { per_signature: per_signature(AMOUNT + 1), ..price() };
        assert_eq!(refusal_at(&message, higher), differs());
        assert_eq!(refusal_at(&message, RelayPrice { recipient: Address([8; 32]), ..price() }), differs());
        assert_eq!(refusal_at(&message, RelayPrice { mint: Address([8; 32]), ..price() }), differs());
    }

    #[test]
    fn the_fee_pays_for_each_signature() {
        let fee = |co_signers| per_signature(AMOUNT).fee(co_signers).map(NonZeroU64::get).ok();

        assert_eq!(fee(0), Some(AMOUNT));
        assert_eq!(fee(1), Some(2 * AMOUNT));
        assert_eq!(fee(2), None);
        assert!(per_signature(u64::MAX).fee(1).is_err());
    }

    /// Kora refuses a transaction with more signatures than its own limit.
    #[test]
    fn the_signer_limit_is_the_limit_of_kora() {
        let config = include_str!("../../../../devnet/kora.toml");

        assert!(config.lines().any(|line| line == format!("max_signatures = {}", MAX_CO_SIGNERS + 1)));
    }

    /// The payment must leave the Vector system wallet and reach Kora's fee payer.
    #[test]
    fn the_payment_uses_the_actual_source_and_recipient() {
        let wallet = relay().wallet().unwrap();
        let direct = || relay().transaction_with(transfer(wallet, Address([3; 32]), 1)).unwrap();
        let mut transaction = direct();
        let passthrough = transaction.instructions.last_mut().unwrap();
        let recipient = passthrough.accounts.iter_mut().rev().find(|meta| meta.address == PAYER).unwrap();
        recipient.address = Address([8; 32]);
        assert_eq!(refusal(&transaction), Some("wrong Vector relay payment".to_owned()));

        let mut transaction = direct();
        let passthrough = transaction.instructions.last_mut().unwrap();
        let source = passthrough.accounts.iter_mut().rev().find(|meta| meta.address == wallet).unwrap();
        source.address = Address([8; 32]);
        assert_eq!(refusal(&transaction), Some("wrong Vector relay payment".to_owned()));
    }

    /// A new account's key signs beside Kora with its own signature of the message. A missing, wrong
    /// or extra signature is refused.
    #[test]
    fn a_new_signer_beside_kora_needs_its_own_signature() {
        use intents_client::{Keypair, Signer as _};

        let wallet = relay().wallet().unwrap();
        let mint = Keypair::new();
        let address = Address(mint.pubkey().to_bytes());
        let mut primary = transfer(wallet, Address([3; 32]), 1);
        primary.accounts.push(AccountMeta { address, role: AccountRole::WritableSigner });
        let underpaid = message(&relay().transaction_with(primary.clone()).unwrap());
        let message = message(&relay_for_two().transaction_with(primary).unwrap());
        let signed = CoSignature { address, signature: mint.sign_message(message.bytes()).into() };

        assert_eq!(refusal_signed(&message, price(), &[signed]), None);
        assert_eq!(refusal_signed(&underpaid, price(), &[signed]), differs());
        assert_eq!(refusal_signed(&message, price(), &[]), Some(UNSIGNED.to_owned()));
        let wrong = CoSignature { signature: [7; 64], ..signed };
        let refused = Some("a co-signature does not sign this message".to_owned());
        assert_eq!(refusal_signed(&message, price(), &[wrong]), refused);
        let other = CoSignature { address: Address([9; 32]), ..signed };
        assert_eq!(refusal_signed(&message, price(), &[signed, other]), Some(UNSIGNED.to_owned()));
    }

    /// A header can list a signer that no instruction names. The network charges its signature too.
    #[test]
    fn the_gateway_counts_every_signer_of_the_header() {
        let with_signers = |relay: RelayFixture, signers: u8| {
            let mut bytes = message(&relay.transaction().unwrap()).bytes().to_vec();
            // The signer count of a v1 header follows the version byte.
            bytes[1] = signers;

            WireMessage::parse(&bytes).unwrap()
        };

        assert_eq!(with_signers(relay(), 2).signers().len(), 2);
        assert_eq!(refusal_at(&with_signers(relay(), 2), price()), differs());
        assert_eq!(refusal_at(&with_signers(relay_for_two(), 2), price()), Some(UNSIGNED.to_owned()));
        let refused = Some("a relay admits one new key beside Kora".to_owned());
        assert_eq!(refusal_at(&with_signers(relay_for_two(), 3), price()), refused);
    }

    /// The relayer as the source of a transfer in the intent, or as an account that the intent funds.
    #[test]
    fn refuses_the_relayer_inside_the_primary_span() {
        let wallet = relay().wallet().unwrap();
        for primary in [transfer(PAYER, Address([5; 32]), 1), transfer(wallet, PAYER, 1)] {
            let transaction = relay().transaction_with(primary).unwrap();

            assert_eq!(refusal(&transaction), Some("the relay payer appears inside the primary span".to_owned()));
        }
    }

    #[test]
    fn refuses_an_extra_instruction() {
        let mut extra = relay().transaction().unwrap();
        extra.instructions.push(Instruction { program: Address([7; 32]), accounts: Vec::new(), data: Vec::new() });

        assert_eq!(refusal(&extra), Some("wrong Vector relay shape".to_owned()));
    }

    /// The decoded message carries the budget of its v1 config, so a price or a limit past the bound
    /// is refused before Kora signs.
    #[test]
    fn refuses_a_priority_fee_or_an_unbounded_compute_limit() {
        let priced = Transaction { priority_fee_lamports: 1, ..relay().transaction().unwrap() };
        assert_eq!(refusal(&priced), Some("a Vector relay pays no priority fee".to_owned()));

        let unlimited = Transaction {
            budget: Budget { compute_unit_limit: RELAY_BUDGET.compute_unit_limit + 1, ..RELAY_BUDGET },
            ..relay().transaction().unwrap()
        };
        let refused = Some("the Vector relay compute unit limit exceeds its bound".to_owned());
        assert_eq!(refusal(&unlimited), refused);

        let unset = Transaction { budget: Budget { compute_unit_limit: 0, ..RELAY_BUDGET }, ..unlimited };
        assert_eq!(refusal(&unset), Some("a Vector relay sets a compute unit limit".to_owned()));
    }

    /// Kora signs as the fee payer, so a relay that another account pays is refused.
    #[test]
    fn refuses_another_fee_payer() {
        let transaction = Transaction { fee_payer: Address([8; 32]), ..relay().transaction().unwrap() };

        assert_eq!(refusal(&transaction), Some("the relayer is not the fee payer".to_owned()));
    }

    /// A `Verify` of `verifier` whose buffer slot names `slot`.
    fn verify_at(verifier: Address, slot: Address) -> Transaction {
        let readonly = |address| AccountMeta { address, role: AccountRole::Readonly };
        let accounts = [Address([2; 32]); 6].into_iter().chain([slot]).map(readonly).collect();
        let verify = Instruction { program: verifier, accounts, data: vec![0] };

        Transaction { fee_payer: PAYER, instructions: vec![verify], budget: Budget::MAXIMUM, priority_fee_lamports: 0 }
    }

    /// The gateway's refusal of a `Verify` whose slot holds `account`, with `writer` named.
    fn buffer_refusal(
        verifier: Address,
        slot: Address,
        account: Option<Account>,
        writer: Option<Address>,
    ) -> Option<String> {
        let quote = Quote { payer: PAYER, price: price(), programs: relay().programs };
        let check = BufferCheck { quote: &quote, slot: Some(slot), slot_account: account.as_ref(), writer };

        check.admit(&verify_at(verifier, slot)).err().map(|error| error.message)
    }

    /// The verifier reads a 2,420-byte account that it owns as a buffer. Only its writer's is admitted.
    #[test]
    fn admits_only_the_signature_buffer_of_the_named_writer() {
        let mldsa44 = relay().programs.mldsa44;
        let writer = Address([42; 32]);
        let buffer = signature_buffer(&mldsa44, &writer).unwrap();
        let held = |owner, len| Some(Account { owner, lamports: 1, data: vec![6; len] });
        let written = || held(mldsa44, ML_DSA_44_SIGNATURE);
        let refused = |text: &str| Some(text.to_owned());

        assert_eq!(buffer_refusal(mldsa44, buffer, written(), Some(writer)), None);
        assert_eq!(
            buffer_refusal(mldsa44, buffer, written(), Some(Address([43; 32]))),
            refused("the Verify reads the signature buffer of another writer")
        );
        assert_eq!(
            buffer_refusal(mldsa44, buffer, written(), None),
            refused("a Verify that reads a signature buffer needs the writer of the buffer")
        );
        let kora_buffer = signature_buffer(&mldsa44, &PAYER).unwrap();
        assert_eq!(
            buffer_refusal(mldsa44, kora_buffer, written(), Some(PAYER)),
            refused("Kora never writes a signature buffer")
        );
    }

    /// An account of another owner or size is no buffer, so the signature is inline and no writer is
    /// named. An Ed25519 `Verify` never reads a buffer.
    #[test]
    fn an_inline_verify_names_no_writer() {
        let programs = relay().programs;
        let writer = Address([42; 32]);
        let buffer = signature_buffer(&programs.mldsa44, &writer).unwrap();
        let held = |owner, len| Some(Account { owner, lamports: 1, data: vec![6; len] });
        let unwritten = "the Verify reads no signature buffer, so the relay names no writer".to_owned();

        for account in [None, held(programs.core, ML_DSA_44_SIGNATURE), held(programs.mldsa44, 64)] {
            assert_eq!(buffer_refusal(programs.mldsa44, buffer, account.clone(), None), None);
            assert_eq!(buffer_refusal(programs.mldsa44, buffer, account, Some(writer)), Some(unwritten.clone()));
        }

        let written = held(programs.mldsa44, ML_DSA_44_SIGNATURE);
        assert_eq!(buffer_refusal(programs.ed25519, buffer, written, None), None);
    }
}
