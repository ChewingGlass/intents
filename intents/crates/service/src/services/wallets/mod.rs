mod bunker;
pub use bunker::BunkerVaults;
pub(crate) mod cancel;
pub(crate) mod owner_key;
pub(crate) mod scope;
pub(crate) mod settings;
mod signed;

use serde::{Deserialize, Serialize};

use sdp_intents_chain::{CachedRpc, ChainError, RecentBlockhash};

use crate::error::ServiceError;
use crate::Service;

pub(crate) use bunker::create;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Wallet {
    /// `lane` is the bunker lane that the text names, 0 when the request names none. A caller
    /// with texts in flight gives each its own lane.
    Bunker { address: String, lane: Option<u8> },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Execution {
    #[default]
    Wallet,
    Relay {
        relay: Relay,
    },
}

impl Execution {
    pub(crate) async fn recent_blockhash(self, chain: &CachedRpc) -> Result<RecentBlockhash, ChainError> {
        match self {
            Self::Wallet => chain.latest_blockhash().await,
            Self::Relay { relay: Relay::LocalKora } => chain.latest_finalized_blockhash().await,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Relay {
    #[serde(rename = "local-kora")]
    LocalKora,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Signer {
    owner_key: crate::owner_signature::OwnerKey,
    addresses: sdp_intents_client::bunker::BunkerAddresses,
    execution: Execution,
    nonces: sdp_intents_client::bunker::BunkerNonces,
    lane: sdp_intents_client::bunker::Lane,
    maximum: sdp_intents_client::bunker::MessageAge,
}

impl Signer {
    pub(crate) fn owner(&self) -> &sdp_intents_spec::Address {
        self.owner_key.address()
    }

    pub(crate) fn owner_key(&self) -> &crate::owner_signature::OwnerKey {
        &self.owner_key
    }

    /// The bunker and the vault that the wallet names.
    pub(crate) fn addresses(&self) -> sdp_intents_client::bunker::BunkerAddresses {
        self.addresses
    }

    pub(crate) fn execution(&self) -> Execution {
        self.execution
    }

    pub(crate) fn maximum(&self) -> sdp_intents_client::bunker::MessageAge {
        self.maximum
    }

    pub(crate) fn nonces(&self) -> sdp_intents_client::bunker::BunkerNonces {
        self.nonces
    }

    pub(crate) fn lane(&self) -> sdp_intents_client::bunker::Lane {
        self.lane
    }
}

pub(crate) async fn resolve(
    service: &Service,
    wallet: Option<&Wallet>,
    execution: Execution,
    request: &mut crate::requests::plan::PlanRequest,
) -> Result<Option<Signer>, ServiceError> {
    let Some(Wallet::Bunker { address, lane }) = wallet else {
        return match execution {
            Execution::Wallet => Ok(None),
            Execution::Relay { .. } => {
                Err(ServiceError::invalid_request("relay execution requires a supported wallet"))
            }
        };
    };
    let lane = sdp_intents_client::bunker::Lane::try_from(lane.unwrap_or(0))
        .map_err(|_| ServiceError::invalid_request("wallet.lane is 0 to 7"))?;
    let identity = bunker::identity(service, address).await?;
    crate::bunker::configure_request(request, &identity.addresses.vault(), identity.maximum)?;

    if let Execution::Relay { relay: Relay::LocalKora } = execution {
        let relay = service
            .bunker_relay
            .as_ref()
            .ok_or_else(|| ServiceError::not_found("relayDisabled", "local-kora is unavailable"))?;
        let payers = request.payers.get_or_insert_default();
        let fee = sdp_intents_client::json::base58(&relay.payer());
        if payers.fee.as_ref().is_some_and(|chosen| chosen != &fee) {
            return Err(ServiceError::invalid_request("payers.fee conflicts with the selected relay"));
        }

        payers.fee = Some(fee);
    }

    Ok(Some(Signer {
        owner_key: identity.owner_key,
        addresses: identity.addresses,
        execution,
        nonces: identity.nonces,
        lane,
        maximum: identity.maximum,
    }))
}
