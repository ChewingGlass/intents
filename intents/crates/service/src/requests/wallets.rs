use crate::wallets::Execution;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum CreateWallet {
    Bunker {
        owner: String,
        #[serde(default)]
        execution: Execution,
        payers: Option<WalletPayers>,
    },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WalletPayers {
    pub fee: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum SettingsRequest {
    #[serde(rename_all = "camelCase")]
    Prepare {
        max_message_age_seconds: u32,
        #[serde(default)]
        execution: Execution,
        payers: Option<WalletPayers>,
    },
    Submit {
        authorization: SettingsAuthorization,
        signature: String,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SettingsAuthorization {
    pub max_message_age_seconds: u32,
    pub issued_at: u64,
    pub expires_at: u64,
    pub nonce: String,
    pub execution: Execution,
    pub payers: Option<WalletPayers>,
}

/// `lane` is `null` to cancel every text that has not run, or the lane whose texts stop. Relay
/// execution sponsors the cancel. Otherwise `payers.fee` pays and signs its transaction.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum CancelRequest {
    Prepare {
        lane: Option<u8>,
        #[serde(default)]
        execution: Execution,
        payers: Option<WalletPayers>,
    },
    Submit {
        authorization: CancelAuthorization,
        signature: String,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CancelAuthorization {
    pub lane: Option<u8>,
    pub nonce: String,
    #[serde(default)]
    pub execution: Execution,
    pub payers: Option<WalletPayers>,
}

/// `signatures` holds a base58 signature of the message from each key beside Kora that signs it,
/// such as the mint of a new token.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RelayRequest {
    pub message_bytes: String,
    #[serde(default)]
    pub signatures: Vec<RelaySignature>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RelaySignature {
    pub address: String,
    pub signature: String,
}
