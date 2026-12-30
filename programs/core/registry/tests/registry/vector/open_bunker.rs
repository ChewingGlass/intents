//! A new wallet opens with one signed text that labels the wallet in its own book.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the helpers panic like the tests that call them"
)]

use intents_registry_client as registry_client;

use super::*;

const OPEN_INTERFACE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/interfaces/bunker/open.json");
const OPEN: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/bunker/open.json");

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

#[test]
fn opening_a_bunker_writes_its_name_into_its_own_book() {
    let mut setup = Setup::for_definition(OPEN_INTERFACE, OPEN).unwrap();
    let wallet = setup.wallet.system_address();
    setup.svm.airdrop(&wallet, SOL).unwrap();
    let request = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/bunker.open@^1",
            "implementation":"solana.org/intents.bunker.open@^1",
            "inputs":{{"owner":"{wallet}","name":"Bunker 0"}}}}"#
    );
    let documents = setup.published.compile(&request, &setup.payer.pubkey()).unwrap();
    let plan = setup.planned(&[&documents], None).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();

    let text = &statement.text;
    assert!(text.contains("open bunker \"my vault\" as \"Bunker 0\", where the name is public on-chain"), "{text}");
    assert!(!text.contains(&wallet.to_string()), "{text}");

    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None).unwrap();
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();

    let book = registry_client::labels_address(&spec_address(&wallet), "").unwrap();
    let data = setup.svm.get_account(&Address::new_from_array(book.0)).unwrap().data;

    assert!(contains(&data, b"Bunker 0"));
    assert!(contains(&data, b"wallet"));
    assert!(contains(&data, wallet.as_ref()));
}
