use crate::wallets::Execution;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum CreateWallet {
    /// The bunker of `createKey` and its default vault. A bunker that is not open yet opens with
    /// the owner's `signature` of the open text, and the create key signs the open. A request
    /// without the signature gets the text to sign. `ownerKind` is 0 for Ed25519 and 1 for ML-DSA-44.
    /// A relayed open answers its message first. The request again with `messageBytes` and the
    /// create key's base58 `createKeySignature` of it sends the open.
    #[serde(rename_all = "camelCase")]
    Bunker {
        create_key: String,
        owner: String,
        #[serde(default)]
        owner_kind: u8,
        #[serde(default)]
        execution: Execution,
        payers: Option<WalletPayers>,
        signature: Option<String>,
        signed_form: Option<serde_json::Value>,
        message_bytes: Option<String>,
        create_key_signature: Option<String>,
    },
}

/// A key for the bunker program to store, for an owner whose kind stores its key. `owner` is the
/// base58 SHA-256 of the key, and `publicKey` is the key in base64. Kora sponsors the account.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RegisterOwnerKey {
    pub owner_kind: u8,
    pub owner: String,
    pub public_key: String,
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
        #[serde(rename = "signedForm")]
        signed_form: Option<serde_json::Value>,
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

/// A change of the vault's scope. Each name is a canonical rule, such as
/// `interface:chewing.glass/token.transfer@^1`. `mode` is the mode after the change.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum ScopeRequest {
    Prepare {
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
        mode: ScopeModeName,
        #[serde(default)]
        execution: Execution,
        payers: Option<WalletPayers>,
    },
    Submit {
        authorization: ScopeAuthorization,
        signature: String,
        #[serde(rename = "signedForm")]
        signed_form: Option<serde_json::Value>,
    },
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ScopeModeName {
    Open,
    Scoped,
    NarrowOnly,
    Frozen,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ScopeAuthorization {
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub mode: ScopeModeName,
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
        #[serde(rename = "signedForm")]
        signed_form: Option<serde_json::Value>,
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
    /// The message that writes the owner's signature to the relay's buffer, when the execute in
    /// `message_bytes` reads it from there. The relay lands it first.
    #[serde(default)]
    pub signature_buffer: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RelaySignature {
    pub address: String,
    pub signature: String,
}
