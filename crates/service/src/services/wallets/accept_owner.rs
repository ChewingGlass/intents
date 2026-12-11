//! An ML-DSA-44 new owner's accept of a proposed owner change (`accept_owner`). The key cannot sign
//! a transaction, so Kora sponsors the accept. The owner first gets the accept text, then sends its
//! signature of it. The service sponsors only the accept of the proposal that the bunker stores,
//! before its expiry, so each sponsored accept follows an admin call that the owner approved. An
//! Ed25519 new owner signs and pays for its own accept.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use sdp_intents_chain::Freshness;
use sdp_intents_client::bunker::{
    self, AcceptProof, BunkerAccount, BunkerOwner, OwnerChange, OwnerKind, OwnerProposal,
};
use sdp_intents_client::json::from_base58;
use sdp_intents_client::message::{MessageVersion, WireMessage};

use super::bunker::{identity, Identity};
use super::signed::invalid;
use crate::owner_signature::{OwnerKey, SignedText};
use crate::requests::wallets::AcceptOwnerRequest;
use crate::{Service, ServiceError};

pub(crate) async fn handle(service: &Service, vault: &str, body: AcceptOwnerRequest) -> Result<Value, ServiceError> {
    let identity = identity(service, vault).await?;
    let (AcceptOwnerRequest::Prepare { owner, expires_at } | AcceptOwnerRequest::Submit { owner, expires_at, .. }) =
        &body;
    let accept = StoredAccept::read(service, &identity, owner, expires_at).await?;
    let payer = service.bunker_relay.as_ref().ok_or_else(|| invalid("local-kora is unavailable"))?.payer();

    match body {
        AcceptOwnerRequest::Prepare { .. } => Ok(json!({ "kind": "sign", "text": accept.text })),
        AcceptOwnerRequest::Submit { signature, .. } => {
            let key = accept.new_owner_key(service).await?;
            let signed = SignedText::read(&signature, None)?;
            let text_signature =
                signed.verified(&key, &accept.text, "the signature does not accept this proposal").map_err(invalid)?;
            let proof = AcceptProof::Signature(text_signature.signature);
            let transaction = bunker::accept_owner_transaction(&payer, &accept.change, &proof).map_err(invalid)?;
            let recent = service.chain.latest_finalized_blockhash().await?;
            let message =
                WireMessage::compile(&transaction, recent.blockhash, MessageVersion::V1, &[]).map_err(invalid)?;
            let signature = crate::kora::submit_sponsored(service, &message, &transaction, accept.written()).await?;

            Ok(json!({ "kind": "done", "signature": signature }))
        }
    }
}

/// The change that the bunker's stored proposal names, and the text that accepts it.
struct StoredAccept {
    change: OwnerChange,
    text: String,
}

impl StoredAccept {
    /// The accept of `owner` until `expires_at`, when the bunker stores the commitment of that
    /// proposal and it has not expired.
    async fn read(service: &Service, identity: &Identity, owner: &str, expires_at: &str) -> Result<Self, ServiceError> {
        let owner = from_base58(owner).ok_or_else(|| invalid("owner is not a base58 address"))?;
        let next = BunkerOwner { owner, kind: OwnerKind::MlDsa44 };
        let expires_at: u64 = expires_at.parse().map_err(|_| invalid("expiresAt is a Unix time"))?;
        let bunker = identity.addresses.bunker();
        let data = service.chain.accounts(&[bunker], Freshness::Uncached).await?.into_iter().next().flatten();
        let stored = data
            .as_ref()
            .and_then(|account| BunkerAccount::parse(&account.data).ok())
            .and_then(|account| account.owner_proposal())
            .ok_or_else(|| invalid("the bunker holds no owner proposal"))?;

        let proposal = OwnerProposal {
            bunker: &bunker,
            owner: &next.owner,
            kind: next.kind,
            expires_at,
            epoch: &identity.nonces.epoch,
        };
        if proposal.commitment() != stored {
            return Err(invalid("the bunker holds another owner proposal, or a later admin call cancelled it"));
        }

        if now()? >= expires_at {
            return Err(invalid("the owner proposal has expired"));
        }

        let previous = BunkerOwner { owner: identity.owner, kind: identity.owner_key.kind() };
        let change = OwnerChange { bunker, previous, next, expires_at };
        let text = bunker::accept_owner_text(&service.cluster, &bunker, &stored);

        Ok(Self { change, text })
    }

    async fn new_owner_key(&self, service: &Service) -> Result<OwnerKey, ServiceError> {
        let address = bunker::key_account_address(self.change.next.kind, &self.change.next.owner).map_err(invalid)?;
        let account = service.chain.accounts(&[address], Freshness::Uncached).await?.into_iter().next().flatten();

        OwnerKey::read(self.change.next.kind, self.change.next.owner, account.as_ref()).map_err(invalid)
    }

    /// The accounts that the accept writes, which the answer waits for.
    fn written(&self) -> Vec<sdp_intents_spec::Address> {
        let keys = [self.change.previous, self.change.next]
            .map(|owner| bunker::key_account_address(owner.kind, &owner.owner).ok());

        keys.into_iter().flatten().chain([self.change.bunker]).collect()
    }
}

fn now() -> Result<u64, ServiceError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|_| invalid("the service's clock is before 1970"))
}
