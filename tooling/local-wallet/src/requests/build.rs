use intents_planner::wire::{base58, SpendJson};
use intents_planner::ShieldedSpend;
use intents_spec::Address;
use serde::Deserialize;

use crate::WalletError;

#[derive(Deserialize)]
pub(crate) struct BuildRequest {
    spend: Spend,
    #[serde(default)]
    pub prover: Prover,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Prover {
    #[default]
    Wallet,
    Service,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spend {
    #[serde(flatten)]
    statement: SpendJson,
    #[serde(with = "base58")]
    fee_payer: Address,
    #[serde(with = "base58")]
    rent_payer: Address,
}

pub(crate) struct BuildInputs {
    pub spend: ShieldedSpend,
    pub fee_payer: Address,
    pub rent_payer: Address,
    pub prover: Prover,
}

impl BuildRequest {
    pub fn inputs(self) -> Result<BuildInputs, WalletError> {
        let spend = self.spend.statement.spend();
        let spend =
            spend.ok_or_else(|| WalletError::refused("protocol", "the wallet supports privacy-rings spends"))?;

        Ok(BuildInputs {
            spend,
            fee_payer: self.spend.fee_payer,
            rent_payer: self.spend.rent_payer,
            prover: self.prover,
        })
    }
}
