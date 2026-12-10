use sdp_intents_client::{Client, WireMessage};
use sdp_intents_planner::Transaction;
use sdp_intents_spec::Address;

use crate::error::WalletError;

const MAX_FEE_LAMPORTS: u64 = 100_000;
#[cfg(test)]
const LAMPORTS_PER_SIGNATURE: u64 = 5_000;

pub(super) struct FeeDebit {
    payer: Address,
    minimum: u64,
}

impl FeeDebit {
    pub(super) fn from_message(wire: &WireMessage, transaction: &Transaction) -> Result<Self, WalletError> {
        let minimum = wire.estimated_fee(transaction.priority_fee_lamports);
        let debit = Self { payer: transaction.fee_payer, minimum };
        debit.check_ceiling(minimum)?;

        Ok(debit)
    }

    pub(super) fn check(&self, client: &Client, wire: &WireMessage) -> Result<(), WalletError> {
        self.check_quote(client.fee_for_message(wire)?)
    }

    fn check_quote(&self, quote: u64) -> Result<(), WalletError> {
        let minimum = self.minimum;
        if quote < minimum {
            return Err(WalletError::refused(
                "invalidFeeQuote",
                format!("the RPC fee quote of {quote} lamports is below the message fee of {minimum} lamports"),
            ));
        }

        self.check_ceiling(quote)
    }

    fn check_ceiling(&self, fee: u64) -> Result<(), WalletError> {
        if fee > MAX_FEE_LAMPORTS {
            let payer = sdp_intents_client::json::base58(&self.payer);

            return Err(WalletError::refused(
                "feeCeiling",
                format!(
                    "the fee of {fee} lamports for {payer} exceeds the local ceiling of {MAX_FEE_LAMPORTS} lamports"
                ),
            ));
        }

        Ok(())
    }

    #[cfg(test)]
    pub(super) fn for_test(payer: Address) -> Self {
        Self { payer, minimum: LAMPORTS_PER_SIGNATURE }
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_client::{Blockhash, MessageVersion};
    use sdp_intents_planner::Budget;

    use super::*;

    const PAYER: Address = Address([1; 32]);

    fn message(version: MessageVersion, priority_fee_lamports: u64) -> WireMessage {
        let transaction =
            Transaction { fee_payer: PAYER, instructions: vec![], budget: Budget::MAXIMUM, priority_fee_lamports };

        WireMessage::compile(&transaction, Blockhash::default(), version, &[]).unwrap()
    }

    #[test]
    fn checks_the_priority_fee_in_each_wire_version() {
        for version in [MessageVersion::Legacy, MessageVersion::V0, MessageVersion::V1] {
            let wire = message(version, 1_000_000);
            let transaction = wire.decode(&[]).unwrap();

            assert_eq!(FeeDebit::from_message(&wire, &transaction).err().unwrap().code, "feeCeiling");

            let wire = message(version, 0);
            let low = FeeDebit::from_message(&wire, &wire.decode(&[]).unwrap()).unwrap();
            assert!(low.check_quote(LAMPORTS_PER_SIGNATURE).is_ok());
            assert_eq!(low.check_quote(0).unwrap_err().code, "invalidFeeQuote");
            assert_eq!(low.check_quote(MAX_FEE_LAMPORTS + 1).unwrap_err().code, "feeCeiling");
        }
    }
}
