use super::{plan::JsonInteger, wire::Instruction};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Owner {
    pub owner: String,
    pub derivation: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterRequest {
    #[serde(flatten)]
    pub credentials: Owner,
    pub fee_payer: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareRequest {
    #[serde(flatten)]
    pub credentials: Owner,
    pub fee_payer: String,
    pub action: Action,
}

#[derive(Deserialize)]
pub struct AssetAmount {
    pub mint: String,
    pub amount: JsonInteger,
}

/// `depositor` is the account that a shield deposits from and that co-signs it. A relayer's key
/// pays only the fee, so the depositor is never the fee payer.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    Shield {
        #[serde(flatten)]
        asset: AssetAmount,
        depositor: String,
    },
    Transfer {
        #[serde(flatten)]
        asset: AssetAmount,
        recipient: String,
    },
}

impl Action {
    pub fn asset(&self) -> &AssetAmount {
        match self {
            Self::Shield { asset, .. } | Self::Transfer { asset, .. } => asset,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionRequest {
    pub fee_payer: String,
    pub call: ProofCall,
    pub proof: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProofCall {
    pub instruction: Instruction,
    pub proof_offset: u64,
}
