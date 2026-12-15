//! Refuses a destination that cannot spend what it receives. A Squads multisig account is owned by
//! the Squads program, and the vault PDA signs for it, so funds sent to the account are stuck. The
//! check reads the destination account from chain and decides by its owner and its type, never by a
//! label. The destinations are the addresses of the `inflow` postconditions of the intent.
//!
//! RPC: one `getMultipleAccounts` for the destinations of an intent, when it has any.

use serde_json::Value;

use intents_chain::{CachedRpc, Freshness};
use intents_client::json::base58;
use intents_engine::Recipe;
use intents_planner::Account;
use intents_spec::{Address, Check};

use crate::error::ServiceError;

/// The Anchor discriminator of a Squads `Multisig` account, the first 8 bytes of
/// `sha256("account:Multisig")`.
const MULTISIG_DISCRIMINATOR: [u8; 8] = [0xe0, 0x74, 0x79, 0xba, 0x44, 0xa1, 0x4f, 0xec];

/// A destination that cannot spend, with the sentence that says why.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub address: Address,
    pub message: String,
}

/// An account that cannot sign for itself, by its owner and then its type.
fn refusal_for(address: &Address, account: &Account) -> Option<Refusal> {
    if account.owner != intents_squads::SQUADS_PROGRAM {
        return None;
    }

    let name = base58(address);
    let message = match account.data.starts_with(&MULTISIG_DISCRIMINATOR) {
        true => match intents_squads::vault_address(address) {
            Ok(vault) => format!(
                "{name} is a Squads multisig account, which cannot spend what it holds. Send to its vault {} instead",
                base58(&vault)
            ),
            Err(_) => format!("{name} is a Squads multisig account, which cannot spend what it holds"),
        },
        false => format!("{name} is an account of the Squads program, which cannot spend what it holds"),
    };

    Some(Refusal { address: *address, message })
}

/// The addresses that the intent pays: the `to` of each `inflow` that resolves from the inputs.
pub(crate) fn destinations(recipe: &Recipe<'_>) -> Vec<Address> {
    let Ok(conditions) = recipe.conditions(&[]) else { return Vec::new() };
    let mut found: Vec<Address> = Vec::new();

    for condition in conditions.flatten() {
        if let Check::Inflow { to, .. } = condition {
            if !found.contains(&to) {
                found.push(to);
            }
        }
    }

    found
}

/// The first destination of the intent that cannot spend, or `None`.
pub(crate) async fn refusal(chain: &CachedRpc, recipe: &Recipe<'_>) -> Result<Option<Refusal>, ServiceError> {
    let destinations = destinations(recipe);
    if destinations.is_empty() {
        return Ok(None);
    }

    let accounts = chain.accounts(&destinations, Freshness::Live).await?;

    Ok(destinations
        .iter()
        .zip(accounts)
        .find_map(|(address, account)| account.and_then(|account| refusal_for(address, &account))))
}

/// The name of the input whose value is `address`, so a client shows the refusal on that input.
pub(crate) fn input_named(inputs: &Value, address: &Address) -> Option<String> {
    let text = base58(address);

    inputs.as_object()?.iter().find_map(|(name, value)| (value.as_str() == Some(text.as_str())).then(|| name.clone()))
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    fn account(owner: Address, data: &[u8]) -> Account {
        Account { owner, lamports: 1, data: data.to_vec() }
    }

    fn multisig_data() -> Vec<u8> {
        [MULTISIG_DISCRIMINATOR.as_slice(), &[0; 64]].concat()
    }

    #[test]
    fn the_discriminator_is_the_anchor_one_of_multisig() {
        let hash = Sha256::digest(b"account:Multisig");

        assert_eq!(hash.get(..8), Some(MULTISIG_DISCRIMINATOR.as_slice()));
    }

    #[test]
    fn a_multisig_account_is_refused_and_names_its_vault() {
        let multisig = Address([7; 32]);
        let vault = intents_squads::vault_address(&multisig).unwrap();
        let found = refusal_for(&multisig, &account(intents_squads::SQUADS_PROGRAM, &multisig_data())).unwrap();

        assert!(found.message.contains(&base58(&vault)), "{}", found.message);
        assert!(found.message.contains("multisig account"), "{}", found.message);
    }

    #[test]
    fn another_account_of_the_squads_program_is_refused() {
        let found = refusal_for(&Address([8; 32]), &account(intents_squads::SQUADS_PROGRAM, &[1; 40]));

        assert!(found.is_some_and(|found| found.message.contains("account of the Squads program")));
    }

    #[test]
    fn a_system_wallet_and_a_vault_pass() {
        let multisig = Address([7; 32]);
        let vault = intents_squads::vault_address(&multisig).unwrap();

        assert_eq!(refusal_for(&Address([9; 32]), &account(Address([0; 32]), &[])), None);
        assert_eq!(refusal_for(&vault, &account(Address([0; 32]), &[])), None);
    }

    #[test]
    fn a_data_account_of_another_program_is_not_decided_by_its_data() {
        assert_eq!(refusal_for(&Address([9; 32]), &account(Address([3; 32]), &multisig_data())), None);
    }

    #[test]
    fn the_input_that_holds_the_address_is_named() {
        let address = Address([7; 32]);
        let inputs = serde_json::json!({ "from": "x", "to": base58(&address) });

        assert_eq!(input_named(&inputs, &address).as_deref(), Some("to"));
    }
}
