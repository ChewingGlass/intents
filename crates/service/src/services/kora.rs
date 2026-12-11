//! Local Kora proof of concept. Kora's paid path accepts SPL payments, so the gateway admits only
//! bunker calls that enforce its exact SOL/token quote onchain, then asks a free-priced Kora to
//! sign. The gateway holds no signing key. The vault pays operation rent within its signed cap.
//!
//! A new account that must sign, such as the mint of a new token, co-signs the relayed transaction.
//! Its caller made the key and sends its signature. Kora pays the network fee of every signature,
//! so the vault pays the quote once for each signature.

use std::num::NonZeroU64;
use std::time::Duration;

use base64::Engine as _;
use serde_json::{json, Value};
use solana_signature::Signature;
use solana_transaction::versioned::VersionedTransaction;

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker::{self, BunkerCall, RelayFee};
use sdp_intents_client::json::{base58, base64, from_base58};
use sdp_intents_client::message::{read_transaction, MessageVersion, WireMessage};
use sdp_intents_client::relay::Relay;
use sdp_intents_planner::Transaction;
use sdp_intents_spec::Address;

use crate::ServiceError;

mod registration;

pub use registration::{Devnet, Sponsorship};
use registration::{RegistrationBudget, Setup};

pub struct KoraRelay {
    client: reqwest::Client,
    endpoint: String,
    api_key: Option<String>,
    payer: Address,
    fee: RelayFee,
    registrations: RegistrationBudget,
}

/// A key that signs the relayed message beside Kora, with its signature.
#[derive(Clone, Copy)]
pub(crate) struct CoSignature {
    pub address: Address,
    pub signature: [u8; 64],
}

struct AdmittedRelay<'a> {
    message: &'a WireMessage,
    /// One per signer of the message, in its order. Kora's own is empty until Kora signs.
    signatures: Vec<Signature>,
    written: Vec<Address>,
}

impl<'a> AdmittedRelay<'a> {
    /// `buffer_write` is the message that writes the execute's signature buffer, when the execute
    /// reads its signature from there.
    fn parse(
        message: &'a WireMessage,
        relay: &KoraRelay,
        co_signatures: &[CoSignature],
        buffer_write: Option<&WireMessage>,
    ) -> Result<Self, ServiceError> {
        message.check_size()?;
        let transaction = message.decode(&[])?;
        let signatures = message.signers().len().saturating_add(usize::from(buffer_write.is_some()));
        let call = review(&transaction, signatures, relay.payer, &relay.fee)?;
        match (&call.signature, buffer_write) {
            (bunker::RelayedSignature::Args(_), None) => {}
            (bunker::RelayedSignature::Buffer { buffer }, Some(write)) => {
                review_buffer_write(write, &call, buffer, relay.payer)?
            }
            _ => return Err(refused("a signature buffer write comes only with the execute that reads it")),
        }

        let signatures = signatures_beside(message, relay.payer, co_signatures)?;
        let written: std::collections::HashSet<Address> = transaction
            .instructions
            .iter()
            .flat_map(|instruction| &instruction.accounts)
            .filter(|account| account.role.writable())
            .map(|account| account.address)
            .chain([relay.payer])
            .collect();

        Ok(Self { message, signatures, written: written.into_iter().collect() })
    }

    /// A message that Kora pays for alone. Each other signer gives its signature in `co_signatures`.
    fn sponsored(
        message: &'a WireMessage,
        relay: &KoraRelay,
        written: Vec<Address>,
        co_signatures: &[CoSignature],
    ) -> Result<Self, ServiceError> {
        Ok(Self { message, signatures: signatures_beside(message, relay.payer, co_signatures)?, written })
    }
}

/// Kora signs first. Every other signer needs exactly one valid signature of the message from
/// `co_signatures`, and `co_signatures` names no other key.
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

        Ok(Self {
            client,
            endpoint: endpoint.to_owned(),
            api_key,
            payer,
            fee: RelayFee { mint, amount, recipient },
            registrations: RegistrationBudget::new(Sponsorship::None, 0),
        })
    }

    pub fn with_registration_budget(mut self, sponsorship: Sponsorship, lamports: u64) -> Self {
        self.registrations = RegistrationBudget::new(sponsorship, lamports);
        self
    }

    pub fn payer(&self) -> Address {
        self.payer
    }
    pub fn fee(&self) -> RelayFee {
        self.fee
    }

    /// The fee of a transaction that `signatures` keys sign. Kora pays each signature's network fee.
    pub fn fee_for(&self, signatures: NonZeroU64) -> Result<RelayFee, ServiceError> {
        let amount = self.fee.amount.checked_mul(signatures).ok_or_else(|| refused("the relay fee overflows"))?;

        Ok(RelayFee { amount, ..self.fee })
    }

    pub fn quote(&self) -> Value {
        json!({ "feePayer": base58(&self.payer), "recipient": base58(&self.fee.recipient),
            "mint": base58(&self.fee.mint), "amount": self.fee.amount.to_string() })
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

/// Reads the wire transaction, never a caller's `checkedBy` label. Only one paid execute, with an
/// optional matching open, is admitted (`RelayedCall::parse`), and the relayer pays nowhere else
/// (`Relay::parse`). The network charges each signature of the message's header and of a signature
/// buffer's write, so the quote counts `signatures`, the signers of both. The bunker verifies the
/// signature and the exact payment. Kora simulates it and checks its own fee-payer policies before
/// signing.
///
/// The paid execute pays the quote, which does not cover the open's rent: the fee can be a token,
/// which has no rate to SOL here. So Kora pays the rent of one bunker and its vault's book for each
/// paid execute.
fn review(
    transaction: &Transaction,
    signatures: usize,
    payer: Address,
    fee: &RelayFee,
) -> Result<bunker::RelayedCall, ServiceError> {
    if transaction.fee_payer != payer || transaction.priority_fee_lamports != 0 {
        return Err(refused("the transaction needs Kora's fee payer and zero priority fee"));
    }
    Relay::parse(transaction).map_err(refused)?.ok_or_else(|| refused("the transaction is no bunker relay"))?;
    let quoted = u64::try_from(signatures)
        .ok()
        .and_then(NonZeroU64::new)
        .and_then(|signatures| fee.amount.checked_mul(signatures))
        .ok_or_else(|| refused("the relay fee overflows"))?;

    let call = bunker::RelayedCall::parse(transaction).map_err(refused)?;
    let payment = call.payment.ok_or_else(|| refused("the relay requires a paid bunker execute"))?;

    if payment.amount != quoted.get() {
        return Err(refused("the payment differs from the relay's quote"));
    }

    if payment.recipient != fee.recipient {
        return Err(refused("the payment names another recipient"));
    }

    if payment.mint != fee.mint {
        return Err(refused("the payment names another mint"));
    }

    if call.open.is_some_and(|open| open.payer != payer) {
        return Err(refused("the open must be paid by the relay's fee payer"));
    }

    Ok(call)
}

/// The buffer write must be Kora's canonical write, to its own buffer for the executed bunker, which
/// the execute names. The execute's quote pays for its signature, and the execute returns the
/// buffer's rent to Kora. A write that no execute reads holds its rent until Kora's next write to
/// that buffer, which replaces it.
fn review_buffer_write(
    write: &WireMessage,
    call: &bunker::RelayedCall,
    named: &Address,
    payer: Address,
) -> Result<(), ServiceError> {
    write.check_size()?;
    let transaction = write.decode(&[])?;
    let [instruction] = transaction.instructions.as_slice() else {
        return Err(refused("the buffer write holds one instruction"));
    };
    let signature = bunker::written_signature(&instruction.data).map_err(refused)?;
    let expected = bunker::signature_buffer_transaction(&payer, &call.bunker, signature).map_err(failed)?;
    let expected = WireMessage::compile(&expected, *write.solana().recent_blockhash(), write.version(), &[])?;
    let buffer = bunker::signature_buffer_address(&call.bunker, &payer).map_err(failed)?;

    if write.signers() != [payer] || write.bytes() != expected.bytes() || *named != buffer {
        return Err(refused("the buffer write differs from the relay's write for the execute"));
    }

    Ok(())
}

/// `buffer_write` is the message that writes the execute's signature buffer. It lands first, and
/// the answer is the execute's signature.
pub(crate) async fn submit(
    service: &crate::Service,
    bytes: &str,
    buffer_write: Option<&str>,
    co_signatures: &[CoSignature],
) -> Result<String, ServiceError> {
    let relay = service
        .bunker_relay
        .as_ref()
        .ok_or_else(|| ServiceError::not_found("relayDisabled", "no local Kora is configured"))?;
    let read = |bytes: &str| WireMessage::parse(&from_base64(bytes).map_err(failed)?).map_err(ServiceError::from);
    let message = read(bytes)?;
    let buffer_write = buffer_write.map(read).transpose()?;
    let admitted = AdmittedRelay::parse(&message, relay, co_signatures, buffer_write.as_ref())?;

    if let Some(write) = &buffer_write {
        let written = write
            .decode(&[])?
            .instructions
            .iter()
            .flat_map(|instruction| &instruction.accounts)
            .filter(|account| account.role.writable())
            .map(|account| account.address)
            .collect();
        send(service, relay, &AdmittedRelay::sponsored(write, relay, written, &[])?).await?;
    }

    send(service, relay, &admitted).await
}

/// Kora pays for the canonical transaction of `open`, which the create key signed in
/// `co_signatures`.
pub(crate) async fn open_bunker(
    service: &crate::Service,
    message: &WireMessage,
    owner: &Address,
    open: &bunker::BunkerOpen<'_>,
    co_signatures: &[CoSignature],
) -> Result<String, ServiceError> {
    let relay = service
        .bunker_relay
        .as_ref()
        .ok_or_else(|| ServiceError::not_found("relayDisabled", "no local Kora is configured"))?;
    if !bunker::is_canonical_open(message, relay.payer, open).map_err(failed)? {
        return Err(refused("the open differs from the canonical open"));
    }

    message.check_size()?;
    let admitted = AdmittedRelay::sponsored(message, relay, Vec::new(), co_signatures)?;
    relay.registrations.admit(service, &Setup { message, owner }).await?;
    let signed = relay.sign(&admitted).await?;

    Ok(service.chain.send(&signed).await?.to_string())
}

/// Kora pays the rent of the key account of `owner`'s ML-DSA-44 `public_key`. The service builds the
/// one canonical `register_key` transaction, so the caller names only the key.
pub(crate) async fn register_owner_key(
    service: &crate::Service,
    owner: &Address,
    public_key: &[u8],
) -> Result<String, ServiceError> {
    let relay = service
        .bunker_relay
        .as_ref()
        .ok_or_else(|| ServiceError::not_found("relayDisabled", "no local Kora is configured"))?;
    let transaction = bunker::register_key_transaction::<bunker::MlDsa44>(relay.payer, public_key).map_err(refused)?;
    let recent = service.chain.latest_finalized_blockhash().await?;
    let message = WireMessage::compile(&transaction, recent.blockhash, MessageVersion::V1, &[]).map_err(failed)?;
    message.check_size()?;

    let key_account = bunker::owner_key_address::<bunker::MlDsa44>(owner).map_err(refused)?;
    let admitted = AdmittedRelay::sponsored(&message, relay, vec![key_account], &[])?;
    relay.registrations.admit_owner_key(service, &message, owner).await?;

    send(service, relay, &admitted).await
}

/// Sponsors a call that the owner signed and that moves no funds, such as a settings change or a
/// cancel. The message must be the call's canonical transaction. `written` is what the call writes.
pub(crate) async fn submit_owner_call(
    service: &crate::Service,
    message: &WireMessage,
    call: &BunkerCall,
    signature: &bunker::TextSignature<'_>,
    written: Vec<Address>,
) -> Result<String, ServiceError> {
    let relay = service.bunker_relay.as_ref().ok_or_else(|| refused("local-kora is unavailable"))?;
    let transaction = bunker::signed_transaction(call, signature, &relay.payer).map_err(failed)?;
    let expected = WireMessage::compile(&transaction, *message.solana().recent_blockhash(), message.version(), &[])
        .map_err(failed)?;
    if message.signers() != [relay.payer] || message.bytes() != expected.bytes() {
        return Err(refused("the transaction differs from the owner's authorization"));
    }

    message.check_size()?;
    send(service, relay, &AdmittedRelay::sponsored(message, relay, written, &[])?).await
}

/// Has Kora pay for `message`, which must be `transaction` at the message's blockhash with Kora as
/// its only signer.
pub(crate) async fn submit_sponsored(
    service: &crate::Service,
    message: &WireMessage,
    transaction: &Transaction,
    written: Vec<Address>,
) -> Result<String, ServiceError> {
    let relay = service.bunker_relay.as_ref().ok_or_else(|| refused("local-kora is unavailable"))?;
    let expected = WireMessage::compile(transaction, *message.solana().recent_blockhash(), message.version(), &[])
        .map_err(failed)?;
    if message.signers() != [relay.payer] || message.bytes() != expected.bytes() {
        return Err(refused("the transaction differs from the sponsored call"));
    }

    message.check_size()?;
    send(service, relay, &AdmittedRelay::sponsored(message, relay, written, &[])?).await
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

/// A co-signature as a request names it: a base58 address and a base58 Ed25519 signature.
pub(crate) fn co_signature(address: &str, signature: &str) -> Result<CoSignature, ServiceError> {
    let invalid = || ServiceError::invalid_request("a signature is an address and a base58 Ed25519 signature");
    let address = from_base58(address).ok_or_else(invalid)?;
    let signature = bs58::decode(signature).into_vec().ok().and_then(|bytes| bytes.try_into().ok());

    Ok(CoSignature { address, signature: signature.ok_or_else(invalid)? })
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

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_client::bunker::BUNKER_PROGRAM;
    use sdp_intents_planner::{AccountMeta, Budget, Instruction};
    use sdp_intents_registry_client::instruction_discriminator;
    use sdp_intents_spec::AccountRole;

    const PAYER: Address = Address([1; 32]);

    /// `review` with the signers of the message's header, as the gateway calls it.
    fn reviewed(transaction: &Transaction, fee: &RelayFee) -> Result<(), ServiceError> {
        review(transaction, transaction.signers().len(), PAYER, fee).map(drop)
    }

    fn fee() -> RelayFee {
        RelayFee { mint: Address([0; 32]), amount: NonZeroU64::new(5000).unwrap(), recipient: PAYER }
    }

    /// A paid execute's data: vault 0, the payment, an empty invocation, the start, the lane and the nonce,
    /// then the owner's empty envelope, the signature's source in the args, the owner kind and the
    /// signature that end it.
    fn paid(amount: u64) -> Vec<u8> {
        let stated = [&[0; 4][..], &[0; 8], &[0], &[0; 32]].concat();
        let discriminator = instruction_discriminator("execute");
        let signed = [&[0; 4][..], &[0], &[0], &[64, 0, 0, 0], &[7; 64]].concat();

        [&discriminator[..], &[0, 1], &amount.to_le_bytes(), &stated, &signed].concat()
    }

    fn transaction() -> Transaction {
        let data = paid(fee().amount.get());
        let accounts = [
            Address([2; 32]),
            bunker::BunkerAddresses::of(Address([2; 32]), 0).unwrap().vault(),
            Address([4; 32]),
            BUNKER_PROGRAM,
            BUNKER_PROGRAM,
            Address([5; 32]),
            PAYER,
            Address([0; 32]),
        ]
        .into_iter()
        .map(|address| AccountMeta { address, role: AccountRole::Writable })
        .collect();

        Transaction {
            fee_payer: PAYER,
            instructions: vec![Instruction { program: BUNKER_PROGRAM, accounts, data }],
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        }
    }

    /// A paid execute's data that reads the owner's signature from the buffer.
    fn paid_from_buffer(amount: u64) -> Vec<u8> {
        let mut data = paid(amount);
        data.truncate(data.len().saturating_sub(1 + 1 + 4 + 64));
        data.push(1);

        data
    }

    fn message(transaction: &Transaction) -> WireMessage {
        WireMessage::compile(transaction, Default::default(), sdp_intents_client::MessageVersion::V1, &[]).unwrap()
    }

    /// A buffered execute names Kora's buffer for its bunker, and its quote counts the signature of
    /// the buffer's write. Only Kora's canonical write of that buffer comes beside it.
    #[test]
    fn a_buffered_execute_comes_with_the_write_of_its_buffer() {
        let bunker = Address([2; 32]);
        let buffer = bunker::signature_buffer_address(&bunker, &PAYER).unwrap();
        let doubled = fee().amount.checked_mul(NonZeroU64::new(2).unwrap()).unwrap();
        let mut buffered = transaction();
        buffered.instructions[0].data = paid_from_buffer(doubled.get());
        buffered.instructions[0].accounts[bunker::execute_accounts::SIGNATURE_BUFFER] =
            AccountMeta { address: buffer, role: AccountRole::Writable };

        assert!(review(&buffered, 1, PAYER, &fee()).is_err());
        let call = review(&buffered, 2, PAYER, &fee()).unwrap();
        assert_eq!(call.signature, bunker::RelayedSignature::Buffer { buffer });

        let signature = bunker::OwnerSignature::new(1, &[7; 2_420]);
        let write = |writer: &Address, written: &Address| {
            message(&bunker::signature_buffer_transaction(writer, written, signature).unwrap())
        };
        assert!(review_buffer_write(&write(&PAYER, &bunker), &call, &buffer, PAYER).is_ok());
        assert!(review_buffer_write(&write(&PAYER, &Address([8; 32])), &call, &buffer, PAYER).is_err());
        assert!(review_buffer_write(&write(&Address([8; 32]), &bunker), &call, &buffer, PAYER).is_err());
        let other_buffer = bunker::signature_buffer_address(&bunker, &Address([8; 32])).unwrap();
        assert!(review_buffer_write(&write(&PAYER, &bunker), &call, &other_buffer, PAYER).is_err());
    }

    /// The three `register_key` calls of an ML-DSA-44 key fit one v1 transaction with Kora's one
    /// signature.
    #[test]
    fn a_key_registration_fits_one_v1_transaction() {
        let transaction = bunker::register_key_transaction::<bunker::MlDsa44>(PAYER, &[9; 1_312]).unwrap();
        let message = WireMessage::compile(&transaction, Default::default(), MessageVersion::V1, &[]).unwrap();

        assert!(message.check_size().is_ok());
        assert_eq!(message.signers(), [PAYER]);
        assert!(message.bytes().len() < 1_800, "{} B", message.bytes().len());
    }

    #[test]
    fn admits_only_the_exact_quote() {
        assert!(reviewed(&transaction(), &fee()).is_ok());
        let other = RelayFee { amount: NonZeroU64::new(5001).unwrap(), ..fee() };
        assert!(reviewed(&transaction(), &other).is_err());
        let other = RelayFee { recipient: Address([8; 32]), ..fee() };
        assert!(reviewed(&transaction(), &other).is_err());
        let other = RelayFee { mint: Address([8; 32]), ..fee() };
        assert!(reviewed(&transaction(), &other).is_err());
    }

    #[test]
    fn compact_payment_uses_the_actual_recipient_and_mint() {
        let mut compact = transaction();
        compact.instructions[0].data = paid(fee().amount.get());
        assert!(reviewed(&compact, &fee()).is_ok());

        compact.instructions[0].accounts[bunker::execute_accounts::PAYMENT_RECIPIENT].address = Address([8; 32]);
        assert!(reviewed(&compact, &fee()).is_err());

        compact.instructions[0].accounts[bunker::execute_accounts::PAYMENT_RECIPIENT].address = PAYER;
        compact.instructions[0].accounts[bunker::execute_accounts::PAYMENT_MINT].address = Address([8; 32]);
        assert!(reviewed(&compact, &fee()).is_err());
    }

    /// Kora pays each signature's network fee, so a co-signed execute pays the quote twice.
    #[test]
    fn a_new_signer_beside_kora_pays_the_quote_per_signature() {
        let mut co_signed = transaction();
        co_signed.instructions[0]
            .accounts
            .push(AccountMeta { address: Address([9; 32]), role: AccountRole::WritableSigner });
        assert!(reviewed(&co_signed, &fee()).is_err());

        let doubled = fee().amount.checked_mul(NonZeroU64::new(2).unwrap()).unwrap();
        co_signed.instructions[0].data = paid(doubled.get());
        assert!(reviewed(&co_signed, &fee()).is_ok());
    }

    /// A header can list a signer that no instruction names. The network charges its signature too.
    #[test]
    fn the_quote_counts_every_signer_of_the_header() {
        assert!(review(&transaction(), 2, PAYER, &fee()).is_err());

        let mut doubled = transaction();
        doubled.instructions[0].data = paid(fee().amount.get() * 2);
        assert!(review(&doubled, 2, PAYER, &fee()).is_ok());
    }

    /// The relayer as the check's rent payer or as the source of a transfer in the intent.
    #[test]
    fn refuses_the_relayer_where_the_bunker_takes_no_payer() {
        for at in [9, 10] {
            let mut relayed = transaction();
            relayed.instructions[0].accounts.extend([
                AccountMeta { address: Address([6; 32]), role: AccountRole::WritableSigner },
                AccountMeta { address: Address([7; 32]), role: AccountRole::Readonly },
                AccountMeta { address: Address([7; 32]), role: AccountRole::Readonly },
            ]);
            relayed.instructions[0].accounts[at] = AccountMeta { address: PAYER, role: AccountRole::WritableSigner };
            assert!(reviewed(&relayed, &fee()).is_err(), "{at}");
        }
    }

    #[test]
    fn refuses_an_extra_execute_or_an_unrelated_open() {
        let mut extra = transaction();
        extra.instructions.push(extra.instructions[0].clone());
        assert!(reviewed(&extra, &fee()).is_err());

        let signature = [7; 64];
        let signed = bunker::SignedOpen {
            kind: bunker::OwnerKind::Ed25519,
            signature: bunker::TextSignature::ed25519_text(&signature),
        };
        let open = bunker::BunkerOpen { create_key: Address([8; 32]), owner: Address([8; 32]), signed };
        let unrelated = bunker::open_instruction(&PAYER, &open).unwrap();
        let mut extra = transaction();
        extra.instructions.insert(0, unrelated);
        let refused = reviewed(&extra, &fee()).err().map(|error| format!("{error:?}")).unwrap_or_default();
        assert!(refused.contains("the open must belong to the executed bunker"), "{refused}");
    }
}
