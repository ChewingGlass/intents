use base64::engine::general_purpose::STANDARD;

use super::*;
use crate::vector_wallet::vector_wallet_json;

/// The TypeScript tests read the same account from this file.
const FIXTURE: &str = include_str!("../../../../../../packages/intents-client/src/fixtures/migrated-wallet.json");

fn devnet_input() -> Value {
    let (address, account) = wallet_account(VectorPrograms::for_cluster(Cluster::Devnet));

    json!({
        "cluster": "devnet",
        "address": base58(&address),
        "owner": base58(&account.owner),
        "data": STANDARD.encode(&account.data),
    })
}

fn answer(input: &Value) -> Value {
    vector_wallet_json(input.to_string().as_bytes())
}

#[test]
fn the_fixture_is_the_account_and_the_identity_that_it_stores() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let input = devnet_input();

    assert_eq!(fixture["account"], input);
    assert_eq!(fixture["wallet"], answer(&input)["wallet"]);
    assert_eq!(fixture["ownerKey"], base58(&Address(OWNER_KEY)));
}

#[test]
fn an_account_that_vector_does_not_own_is_refused() {
    let mut input = devnet_input();
    input["owner"] = json!(base58(&REGISTRY_PROGRAM));

    assert_eq!(answer(&input)["error"]["code"], "vectorWallet");
    assert_eq!(answer(&input)["error"]["message"], "the account is not owned by Vector");
}
