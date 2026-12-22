//! The landed transactions that name an account. The cache does not hold them: a caller that reads
//! one often keeps what it found.

use serde_json::{json, Value};
use solana_commitment_config::CommitmentConfig;
use solana_rpc_client_api::request::RpcRequest;
use solana_signature::Signature;

use intents_spec::Address;

use crate::calls::RpcMethod;
use crate::{CachedRpc, ChainError};

/// The most signatures that one `getSignaturesForAddress` call returns.
const SIGNATURES_PAGE: usize = 1000;

/// A transaction that the cluster holds at `confirmed`, as [`CachedRpc::confirmed`] read it. Only
/// that read makes one, so it is a fact of the chain and never a caller's claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmed {
    signature: Signature,
    slot: u64,
    succeeded: bool,
}

impl Confirmed {
    pub fn signature(&self) -> &Signature {
        &self.signature
    }

    pub fn slot(&self) -> u64 {
        self.slot
    }

    pub fn succeeded(&self) -> bool {
        self.succeeded
    }
}

/// One entry of `getSignaturesForAddress`.
#[derive(Clone, Debug, PartialEq)]
pub struct SignedEntry {
    pub signature: Signature,
    pub slot: u64,
    pub block_time: Option<i64>,
    /// The transaction's error, as RPC states it, when it failed.
    pub error: Option<Value>,
}

impl SignedEntry {
    fn read(entry: &Value) -> Result<Self, ChainError> {
        let decode = |what: &str| ChainError::Decode(format!("a signature entry has no {what}"));
        let signature = entry.get("signature").and_then(Value::as_str).ok_or_else(|| decode("signature"))?;

        Ok(Self {
            signature: signature.parse().map_err(|_| decode("valid signature"))?,
            slot: entry.get("slot").and_then(Value::as_u64).ok_or_else(|| decode("slot"))?,
            block_time: entry.get("blockTime").and_then(Value::as_i64),
            error: entry.get("err").filter(|error| !error.is_null()).cloned(),
        })
    }
}

impl CachedRpc {
    /// For each signature, the cluster's record of it at `confirmed`, or `None` when the cluster does
    /// not hold it. The lookup searches the cluster's history, so an old transaction is not mistaken
    /// for one that never landed.
    pub async fn confirmed(&self, signatures: &[Signature]) -> Result<Vec<Option<Confirmed>>, ChainError> {
        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::GetSignatureStatuses, 1)?);
        let statuses = client.get_signature_statuses_with_history(signatures).await?.value;

        Ok(signatures
            .iter()
            .zip(statuses)
            .map(|(signature, status)| {
                status.filter(|status| status.satisfies_commitment(CommitmentConfig::confirmed())).map(|status| {
                    Confirmed { signature: *signature, slot: status.slot, succeeded: status.err.is_none() }
                })
            })
            .collect())
    }

    /// The newest `limit` transactions that name `address` before the transaction `before`, at
    /// `confirmed`, newest first, failed ones included. One `getSignaturesForAddress`.
    pub async fn recent_signatures(
        &self,
        address: &Address,
        before: Option<&Signature>,
        limit: usize,
    ) -> Result<Vec<SignedEntry>, ChainError> {
        let before = before.map(Signature::to_string);
        let page = self.signature_page(address, before.as_deref(), limit.min(SIGNATURES_PAGE)).await?;

        page.iter().map(SignedEntry::read).collect()
    }

    async fn signature_page(
        &self,
        address: &Address,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Value>, ChainError> {
        let config = json!({ "limit": limit, "before": before, "commitment": "confirmed" });
        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::GetSignaturesForAddress, 1)?);

        Ok(client
            .send(RpcRequest::GetSignaturesForAddress, json!([bs58::encode(address.0).into_string(), config]))
            .await?)
    }

    /// A landed transaction with its status meta: `getTransaction` with the transaction in base64.
    /// `None` when the cluster does not hold it yet, or no longer.
    pub async fn landed_with_meta(&self, signature: &str) -> Result<Option<Value>, ChainError> {
        let config = json!({ "encoding": "base64", "maxSupportedTransactionVersion": 1, "commitment": "confirmed" });
        let client = self.inner.rpc.client(self.inner.rpc.spend(RpcMethod::GetTransaction, 1)?);
        let landed: Value = client.send(RpcRequest::GetTransaction, json!([signature, config])).await?;

        Ok((!landed.is_null()).then_some(landed))
    }
}
