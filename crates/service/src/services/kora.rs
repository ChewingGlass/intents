//! The local Kora relay for Vector wallets. Kora's paid path accepts SPL payments, so the gateway
//! admits only a Vector relay transaction that pays the exact SOL quote onchain, then asks a
//! free-priced Kora to sign. The gateway holds no signing key.

use std::num::NonZeroU64;
use std::time::Duration;

use base64::Engine as _;
use serde_json::{json, Value};
use solana_signature::Signature;
use solana_transaction::versioned::VersionedTransaction;

use sdp_intents_chain::Freshness;
use sdp_intents_check_call::vector::RelayFee;
use sdp_intents_client::json::{base58, base64, from_base58};
use sdp_intents_client::message::{read_transaction, WireMessage};
use sdp_intents_spec::Address;

use crate::ServiceError;

pub struct KoraRelay {
    client: reqwest::Client,
    endpoint: String,
    api_key: Option<String>,
    payer: Address,
    fee: RelayFee,
}

/// The most keys that sign a relay beside Kora. Kora pays the network fee of each signature, and a
/// new account of an intent, such as a mint, needs one.
const MAX_CO_SIGNERS: usize = 2;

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

    if others.len() > MAX_CO_SIGNERS || co_signatures.len() != others.len() {
        return Err(refused("each signer beside Kora needs one signature, for at most two signers"));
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
        amount: NonZeroU64,
    ) -> Result<Self, ServiceError> {
        let url = reqwest::Url::parse(endpoint).map_err(failed)?;
        if url.scheme() != "http" || !matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) {
            return Err(refused("local Kora needs a loopback HTTP URL and a nonzero fee"));
        }
        let client = http_client()?;
        let answer = call(&client, endpoint, api_key.as_deref(), "getPayerSigner", json!({})).await?;
        let payer = address(answer.get("signer_address"))?;
        let recipient = answer.get("payment_address").map(|value| address(Some(value))).transpose()?.unwrap_or(payer);

        Ok(Self { client, endpoint: endpoint.to_owned(), api_key, payer, fee: RelayFee { mint, amount, recipient } })
    }

    pub fn payer(&self) -> Address {
        self.payer
    }

    pub fn fee(&self) -> RelayFee {
        self.fee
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
    let signed = relay.sign(admitted).await?;
    let signature = service.chain.send(&signed).await?.to_string();
    service
        .chain
        .accounts(&admitted.written, Freshness::Uncached)
        .await
        .map_err(|error| ServiceError::confirmed_read(&signature, error))?;

    Ok(signature)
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
        return Err(failed(error));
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

/// Kora pays for a Vector relay that its signers beside Kora signed in `co_signatures`.
pub(crate) async fn submit_vector(
    service: &crate::Service,
    message: &WireMessage,
    programs: sdp_intents_check_call::vector::VectorPrograms,
    co_signatures: &[CoSignature],
) -> Result<String, ServiceError> {
    let relay = service.relay.as_ref().ok_or_else(|| refused("no local Kora is configured"))?;
    let quote = Quote { payer: relay.payer, fee: relay.fee, programs };
    let admitted = admit_vector(message, &quote, co_signatures)?;

    send(service, relay, &admitted).await
}

/// What Kora charges for a relay, and the programs that the relay calls.
struct Quote {
    payer: Address,
    fee: RelayFee,
    programs: sdp_intents_check_call::vector::VectorPrograms,
}

/// Admits a Vector relay that pays the quote to its payer and charges no priority fee. Kora signs
/// first, and each other signer has its signature in `co_signatures`.
fn admit_vector<'a>(
    message: &'a WireMessage,
    quote: &Quote,
    co_signatures: &[CoSignature],
) -> Result<AdmittedRelay<'a>, ServiceError> {
    let Quote { payer, fee, programs } = *quote;
    message.check_size()?;
    let transaction = message.decode(&[])?;
    let amount = sdp_intents_check_call::relay_payer::vector_fee(&transaction, programs, &payer).map_err(refused)?;
    if fee.mint != Address::default() || fee.recipient != payer || amount != fee.amount.get() {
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
    use sdp_intents_check_call::relay_fixture::{transfer, RelayFixture};
    use sdp_intents_check_call::relay_payer::RELAY_BUDGET;
    use sdp_intents_client::MessageVersion;
    use sdp_intents_planner::{AccountMeta, Budget, Instruction, Transaction};
    use sdp_intents_spec::AccountRole;

    use super::*;

    const PAYER: Address = Address([1; 32]);
    const AMOUNT: u64 = 5_000;

    fn relay() -> RelayFixture {
        RelayFixture::new(PAYER, AMOUNT)
    }

    fn fee() -> RelayFee {
        RelayFee { mint: Address::default(), amount: NonZeroU64::new(AMOUNT).unwrap(), recipient: PAYER }
    }

    fn message(transaction: &Transaction) -> WireMessage {
        WireMessage::compile(transaction, Default::default(), MessageVersion::V1, &[]).unwrap()
    }

    /// The refusal of the gateway, or `None` when it admits `message` at the quote `fee`.
    fn refusal_at(message: &WireMessage, fee: RelayFee) -> Option<String> {
        refusal_signed(message, fee, &[])
    }

    fn refusal_signed(message: &WireMessage, fee: RelayFee, co_signatures: &[CoSignature]) -> Option<String> {
        let quote = Quote { payer: PAYER, fee, programs: relay().programs };

        admit_vector(message, &quote, co_signatures).err().map(|error| error.message)
    }

    const UNSIGNED: &str = "each signer beside Kora needs one signature, for at most two signers";

    fn refusal(transaction: &Transaction) -> Option<String> {
        refusal_at(&message(transaction), fee())
    }

    fn differs() -> Option<String> {
        Some("the Vector relay payment differs from the quote".to_owned())
    }

    #[test]
    fn admits_only_the_exact_quote() {
        let message = message(&relay().transaction().unwrap());
        assert_eq!(refusal_at(&message, fee()), None);

        let amount = NonZeroU64::new(AMOUNT + 1).unwrap();
        assert_eq!(refusal_at(&message, RelayFee { amount, ..fee() }), differs());
        assert_eq!(refusal_at(&message, RelayFee { recipient: Address([8; 32]), ..fee() }), differs());
        assert_eq!(refusal_at(&message, RelayFee { mint: Address([8; 32]), ..fee() }), differs());
    }

    /// The payment must leave the Vector system wallet and reach Kora's fee payer.
    #[test]
    fn the_payment_uses_the_actual_source_and_recipient() {
        let wallet = relay().wallet().unwrap();
        let mut transaction = relay().transaction().unwrap();
        let passthrough = transaction.instructions.last_mut().unwrap();
        let recipient = passthrough.accounts.iter_mut().rev().find(|meta| meta.address == PAYER).unwrap();
        recipient.address = Address([8; 32]);
        assert_eq!(refusal(&transaction), Some("wrong Vector relay payment".to_owned()));

        let mut transaction = relay().transaction().unwrap();
        let passthrough = transaction.instructions.last_mut().unwrap();
        let source = passthrough.accounts.iter_mut().rev().find(|meta| meta.address == wallet).unwrap();
        source.address = Address([8; 32]);
        assert_eq!(refusal(&transaction), Some("wrong Vector relay payment".to_owned()));
    }

    /// A new account's key signs beside Kora with its own signature of the message. A missing, wrong
    /// or extra signature is refused.
    #[test]
    fn a_new_signer_beside_kora_needs_its_own_signature() {
        use sdp_intents_client::{Keypair, Signer as _};

        let wallet = relay().wallet().unwrap();
        let mint = Keypair::new();
        let address = Address(mint.pubkey().to_bytes());
        let mut primary = transfer(wallet, Address([3; 32]), 1);
        primary.accounts.push(AccountMeta { address, role: AccountRole::WritableSigner });
        let message = message(&relay().transaction_with(primary).unwrap());
        let signed = CoSignature { address, signature: mint.sign_message(message.bytes()).into() };

        assert_eq!(refusal_signed(&message, fee(), &[signed]), None);
        assert_eq!(refusal_signed(&message, fee(), &[]), Some(UNSIGNED.to_owned()));
        let wrong = CoSignature { signature: [7; 64], ..signed };
        let refused = Some("a co-signature does not sign this message".to_owned());
        assert_eq!(refusal_signed(&message, fee(), &[wrong]), refused);
        let other = CoSignature { address: Address([9; 32]), ..signed };
        assert_eq!(refusal_signed(&message, fee(), &[signed, other]), Some(UNSIGNED.to_owned()));
    }

    /// A header can list a signer that no instruction names. The network charges its signature too.
    #[test]
    fn the_gateway_counts_every_signer_of_the_header() {
        let mut bytes = message(&relay().transaction().unwrap()).bytes().to_vec();
        // The signer count of a v1 header follows the version byte.
        bytes[1] = 2;
        let message = WireMessage::parse(&bytes).unwrap();

        assert_eq!(message.signers().len(), 2);
        assert_eq!(refusal_at(&message, fee()), Some(UNSIGNED.to_owned()));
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

        let unlimited = Transaction { budget: Budget::MAXIMUM, ..relay().transaction().unwrap() };
        let refused = Some("the Vector relay compute unit limit exceeds its bound".to_owned());
        assert_eq!(refusal(&unlimited), refused);

        let unset = Transaction { budget: Budget { compute_unit_limit: 0, ..RELAY_BUDGET }, ..unlimited };
        assert_eq!(refusal(&unset), Some("a Vector relay sets a compute unit limit".to_owned()));
    }

    /// Kora signs as the fee payer, so a relay that another account pays is refused.
    #[test]
    fn refuses_another_fee_payer() {
        let transaction = Transaction { fee_payer: Address([8; 32]), ..relay().transaction().unwrap() };

        assert_eq!(refusal(&transaction), Some("Kora must sign first, as the fee payer".to_owned()));
    }
}
