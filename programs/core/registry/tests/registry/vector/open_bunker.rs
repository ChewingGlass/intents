//! A new wallet opens with one signed text that labels the wallet and its own scope in its own book.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the helpers panic like the tests that call them"
)]

use intents_registry_client as registry_client;

use super::*;

pub(super) const OPEN_INTERFACE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/interfaces/bunker/open.json");
pub(super) const OPEN: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/bunker/open.json");

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

/// The book after the open: the header, the kinds `wallet` and `scope`, and two entries.
/// `LABEL_BOOK_BYTES` of `packages/intents-client/src/open-bunker.ts` funds this size.
const OPENED_BOOK_LEN: usize = 304;

#[test]
fn opening_a_bunker_writes_its_name_and_its_scope_name_into_its_own_book() {
    let mut setup = Setup::for_definition(OPEN_INTERFACE, OPEN).unwrap();
    let wallet = setup.wallet.system_address();
    setup.svm.airdrop(&wallet, SOL).unwrap();
    let request = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/bunker.open@^2",
            "implementation":"solana.org/intents.bunker.open@^2",
            "inputs":{{"owner":"{wallet}","name":"Bunker 0","scopeName":"Bunker 0 scope"}}}}"#
    );
    let documents = setup.published.compile(&request, &setup.payer.pubkey()).unwrap();
    let plan = setup.planned(&[&documents], None).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();

    println!("{}", statement.text);
    let open = format!(
        "open bunker {wallet} as \"Bunker 0\" and label its scope as \"Bunker 0 scope\", where both names are public on-chain"
    );
    assert!(statement.text.contains(&open), "{}", statement.text);

    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None).unwrap();
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();

    let book = registry_client::labels_address(&spec_address(&wallet), "").unwrap();
    let data = setup.svm.get_account(&Address::new_from_array(book.0)).unwrap().data;

    let scope = registry_client::own_scope_address(&spec_address(&wallet)).unwrap();
    assert!(contains(&data, b"Bunker 0"));
    assert!(contains(&data, b"wallet"));
    assert!(contains(&data, wallet.as_ref()));
    assert!(contains(&data, b"Bunker 0 scope"));
    assert!(contains(&data, b"scope\0"));
    assert!(contains(&data, &scope.0));
    assert_eq!(data.len(), OPENED_BOOK_LEN);
}
