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
use sdp_intents_client::message::{read_transaction, WireMessage};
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
    fn parse(message: &'a WireMessage, relay: &KoraRelay, co_signatures: &[CoSignature]) -> Result<Self, ServiceError> {
        message.check_size()?;
        let transaction = message.decode(&[])?;
        review(&transaction, message.signers().len(), relay.payer, &relay.fee)?;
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

    /// A message that only Kora signs.
    fn sponsored(message: &'a WireMessage, relay: &KoraRelay, written: Vec<Address>) -> Result<Self, ServiceError> {
        Ok(Self { message, signatures: signatures_beside(message, relay.payer, &[])?, written })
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
/// (`Relay::parse`). The network charges each signature of the message's header, so the quote
/// counts `signatures`, the header's signers. The bunker verifies the signature and the exact
/// payment. Kora simulates it and checks its own fee-payer policies before signing.
///
/// The paid execute pays the quote, which does not cover the open's rent: the fee can be a token,
/// which has no rate to SOL here. So Kora pays the rent of one bunker and its vault's book for each
/// paid execute.
fn review(transaction: &Transaction, signatures: usize, payer: Address, fee: &RelayFee) -> Result<(), ServiceError> {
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

    Ok(())
}

pub(crate) async fn submit(
    service: &crate::Service,
    bytes: &str,
    co_signatures: &[CoSignature],
) -> Result<String, ServiceError> {
    let relay = service
        .bunker_relay
        .as_ref()
        .ok_or_else(|| ServiceError::not_found("relayDisabled", "no local Kora is configured"))?;
    let bytes = from_base64(bytes).map_err(failed)?;
    let message = WireMessage::parse(&bytes)?;
    let admitted = AdmittedRelay::parse(&message, relay, co_signatures)?;

    send(service, relay, &admitted).await
}

pub(crate) async fn register_wallet(
    service: &crate::Service,
    message: &WireMessage,
    owner: &Address,
    open: Option<&bunker::SignedOpen<'_>>,
) -> Result<String, ServiceError> {
    let relay = service
        .bunker_relay
        .as_ref()
        .ok_or_else(|| ServiceError::not_found("relayDisabled", "no local Kora is configured"))?;
    let transaction = message.decode(&[])?;
    let expected = bunker::wallet_registration_transaction(relay.payer, owner, open).map_err(failed)?;
    let expected = WireMessage::compile(&expected, *message.solana().recent_blockhash(), message.version(), &[])
        .map_err(failed)?;

    if message.signers() != [relay.payer]
        || transaction.fee_payer != relay.payer
        || transaction.priority_fee_lamports != 0
        || message.bytes() != expected.bytes()
    {
        return Err(refused("the wallet setup differs from the canonical registration"));
    }

    message.check_size()?;
    let admitted = AdmittedRelay::sponsored(message, relay, Vec::new())?;
    relay.registrations.admit(service, &Setup { message, owner, opened: open.is_none() }).await?;
    let signed = relay.sign(&admitted).await?;

    Ok(service.chain.send(&signed).await?.to_string())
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
    send(service, relay, &AdmittedRelay::sponsored(message, relay, written)?).await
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

fn from_base64(text: &str) -> Result<Vec<u8>, base64::DecodeError> {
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
        review(transaction, transaction.signers().len(), PAYER, fee)
    }

    fn fee() -> RelayFee {
        RelayFee { mint: Address([0; 32]), amount: NonZeroU64::new(5000).unwrap(), recipient: PAYER }
    }

    /// A paid execute's data: the payment, an empty invocation, the start, the lane and the nonce,
    /// then the owner's empty envelope, the owner kind and the signature that end it.
    fn paid(amount: u64) -> Vec<u8> {
        let stated = [&[0; 4][..], &[0; 8], &[0], &[0; 32]].concat();
        let discriminator = instruction_discriminator("execute");

        [&discriminator[..], &[1], &amount.to_le_bytes(), &stated, &[0; 4], &[0], &[64, 0, 0, 0], &[7; 64]].concat()
    }

    fn transaction() -> Transaction {
        let data = paid(fee().amount.get());
        let accounts = [
            Address([2; 32]),
            Address([3; 32]),
            Address([4; 32]),
            Address([5; 32]),
            BUNKER_PROGRAM,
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

        compact.instructions[0].accounts[5].address = Address([8; 32]);
        assert!(reviewed(&compact, &fee()).is_err());

        compact.instructions[0].accounts[5].address = PAYER;
        compact.instructions[0].accounts[6].address = Address([8; 32]);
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
        for at in [8, 9] {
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
        let unrelated = bunker::wallet_registration(&PAYER, &Address([8; 32]), Some(&signed)).unwrap();
        let mut extra = transaction();
        extra.instructions.insert(0, unrelated[0].clone());
        let refused = reviewed(&extra, &fee()).err().map(|error| format!("{error:?}")).unwrap_or_default();
        assert!(refused.contains("the open must belong to the executed bunker"), "{refused}");
    }
}
