//! Transactions that land before a text, which only the fee payer signs and pays. A stake pool
//! refuses a deposit until its epoch update ran in the current epoch, and anyone can run the update.
//! The update names two stake accounts for each validator, so with the deposit it can pass the 64
//! accounts of the text's transaction. The update then runs first, in transactions of its own, as
//! upstream's clients send it, and the text is planned over the state after it. The owner's text
//! does not name the update, and its bounds still hold, because the update only makes the pool
//! current.

use intents_chain::Freshness;
use intents_client::json::from_base58;
use intents_planner::{Account, AccountMap, Simulation, SimulationResult, Transaction};
use intents_spec::Address;
use intents_stake_pool::{epoch_update, update_due, validator_list_address, PoolAccounts, SPL_STAKE_POOL};

use serde_json::Value;

use crate::requests::plan::PlanRequest;
use crate::{ErrorCode, Service, ServiceError};

use super::chain_reads::chain_epoch;
use super::refused;

/// The refusal of `stake-builder` for an update that does not fit one transaction with the deposit.
const POOL_UPDATE_TOO_LARGE: &str = "poolUpdateTooLarge";

/// The transactions that land before the text, and the state of the accounts that they write once
/// [`BeforeText::with_state`] ran them.
pub(super) struct BeforeText {
    pub(super) transactions: Vec<Transaction>,
    pub(super) state: Vec<(Address, Account)>,
}

impl BeforeText {
    /// The update of each stake pool that an input of `plan` names and whose update is due, paid by
    /// `fee_payer`, with the state after it. `None` when no pool needs one.
    pub(super) async fn pool_updates(
        service: &Service,
        plan: &PlanRequest,
        fee_payer: Address,
    ) -> Result<Option<Self>, ServiceError> {
        let epoch = chain_epoch(service).await?;
        let named = input_addresses(plan);
        let held = service.chain.accounts(&named, Freshness::Live).await?;
        let mut transactions = Vec::new();

        for (pool, account) in named.iter().zip(held) {
            let Some(account) = account.filter(|account| account.owner == SPL_STAKE_POOL) else { continue };
            if !matches!(update_due(&account.data, epoch), Ok(true)) {
                continue;
            }

            transactions.extend(pool_update(service, *pool, &account.data, fee_payer).await?);
        }

        if transactions.is_empty() {
            return Ok(None);
        }

        Ok(Some(Self { transactions, state: Vec::new() }))
    }

    /// The transactions with the state of the accounts that they write, after they run in order on
    /// the live state.
    pub(super) async fn with_state(self, service: &Service) -> Result<Self, ServiceError> {
        let state = state_after(service, &self.transactions).await?;

        Ok(Self { state, ..self })
    }

    /// Whether the text failed for its size, which an update in transactions of its own can fix:
    /// the transaction passes a limit, or the builder refuses an update that one transaction cannot
    /// hold.
    pub(super) fn can_fix(failed: &ServiceError) -> bool {
        let refusal = failed.details.pointer("/refusal/code").and_then(Value::as_str);

        failed.code == ErrorCode::DoesNotFit || refusal == Some(POOL_UPDATE_TOO_LARGE)
    }

    /// The sentence that the wallet shows beside the text.
    pub(super) fn sentence(&self) -> String {
        format!("Updates the stake pool for this epoch first, which the fee payer pays: {}.", self.count())
    }

    /// Why a relayed text with these transactions is refused. The wallet then sends it with its own
    /// fee payer.
    pub(super) fn relay_refusal(&self) -> ServiceError {
        ServiceError::refused(
            ErrorCode::RelayUnavailable,
            format!(
                "the stake pool needs its update for this epoch, and the update does not fit in the transaction of this text. \
                 The update runs first in {}, and the relay does not pay for the update. Send this text with a fee payer.",
                self.count()
            ),
        )
    }

    fn count(&self) -> String {
        match self.transactions.len() {
            1 => "1 transaction".to_owned(),
            count => format!("{count} transactions"),
        }
    }
}

/// Each address that an input of an intent holds, once.
fn input_addresses(plan: &PlanRequest) -> Vec<Address> {
    let values = plan.intents.iter().flat_map(|intent| intent.inputs.values());
    let mut addresses: Vec<Address> = values.filter_map(|value| value.as_str().and_then(from_base58)).collect();
    addresses.sort_unstable_by_key(|address| address.0);
    addresses.dedup();

    addresses
}

async fn pool_update(
    service: &Service,
    pool: Address,
    pool_data: &[u8],
    fee_payer: Address,
) -> Result<Vec<Transaction>, ServiceError> {
    let list = validator_list_address(pool_data).map_err(|error| refused(error.to_string()))?;
    let list_data = service.chain.account(&list, Freshness::Live).await?.map(|account| account.data);
    let list_data = list_data.ok_or_else(|| refused("the stake pool's validator list does not exist"))?;
    let accounts = PoolAccounts { address: pool, pool: pool_data, validator_list: &list_data };

    epoch_update(&accounts, fee_payer).map_err(|error| refused(error.to_string()))
}

/// The accounts that `transactions` write, after they run in order on the live state.
pub(super) async fn state_after(
    service: &Service,
    transactions: &[Transaction],
) -> Result<Vec<(Address, Account)>, ServiceError> {
    let mut state: Vec<(Address, Account)> = Vec::new();

    for transaction in transactions {
        let observe = transaction.writable_accounts();
        let simulation = Simulation { transaction: transaction.clone(), observe, fixed: None, state: state.clone() };
        let SimulationResult { error, accounts, .. } =
            service.chain.simulate(&simulation, &AccountMap::default()).await?;
        if let Some(error) = error {
            return Err(refused(format!("the stake pool's update fails before the text: {error}")));
        }

        let written = simulation.observe.into_iter().zip(accounts);
        let written: Vec<(Address, Account)> =
            written.filter_map(|(address, account)| account.map(|account| (address, account))).collect();
        state.retain(|(address, _)| !written.iter().any(|(changed, _)| changed == address));
        state.extend(written);
    }

    Ok(state)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use intents_planner::PlanError;

    use super::*;
    use crate::requests::plan::IntentRequest;

    fn before(count: usize) -> BeforeText {
        let transaction = Transaction {
            fee_payer: Address([1; 32]),
            instructions: Vec::new(),
            budget: intents_planner::Budget::MAXIMUM,
            priority_fee_lamports: 0,
        };

        BeforeText { transactions: vec![transaction; count], state: Vec::new() }
    }

    #[test]
    fn the_wallet_shows_the_count_of_update_transactions() {
        assert_eq!(
            before(1).sentence(),
            "Updates the stake pool for this epoch first, which the fee payer pays: 1 transaction."
        );
        assert_eq!(
            before(3).sentence(),
            "Updates the stake pool for this epoch first, which the fee payer pays: 3 transactions."
        );
    }

    /// The wallet sends the text again with its own fee payer when the relay is unavailable.
    #[test]
    fn a_relayed_text_with_an_update_is_refused_for_the_relay() {
        let refusal = before(2).relay_refusal();

        assert_eq!(refusal.code, ErrorCode::RelayUnavailable);
        assert!(refusal.message.contains("The update runs first in 2 transactions"), "{}", refusal.message);
    }

    #[test]
    fn only_a_failure_for_size_runs_the_update_first() {
        let too_many = PlanError::DoesNotFit { limit: intents_planner::Limit::Accounts, used: 66, max: 64 };
        let builder_refused =
            |code: &str| PlanError::Refused { code: code.to_owned(), message: "the builder refused".to_owned() };

        assert!(BeforeText::can_fix(&ServiceError::from(too_many)));
        assert!(BeforeText::can_fix(&ServiceError::from(builder_refused(POOL_UPDATE_TOO_LARGE))));
        assert!(!BeforeText::can_fix(&ServiceError::from(builder_refused("zeroAmount"))));
        assert!(!BeforeText::can_fix(&refused("the wallet needs SOL for rent")));
    }

    #[test]
    fn each_input_address_is_read_once() {
        let pool = "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb";
        let intent = |inputs: Value| IntentRequest {
            interface: "solana.org/stake.liquid@^2".to_owned(),
            implementation: None,
            inputs: inputs.as_object().cloned().unwrap_or_default(),
            stored_executes: None,
            extra: serde_json::Map::new(),
        };
        let plan = PlanRequest {
            spec: "intents@1".to_owned(),
            kind: "plan".to_owned(),
            cluster: None,
            payers: None,
            options: None,
            labels: None,
            display_lists: Vec::new(),
            intents: vec![
                intent(json!({ "pool": pool, "amount": "1000000" })),
                intent(json!({ "pool": pool, "minOut": "1" })),
            ],
            extra: serde_json::Map::new(),
        };

        assert_eq!(input_addresses(&plan), from_base58(pool).into_iter().collect::<Vec<_>>());
    }
}
