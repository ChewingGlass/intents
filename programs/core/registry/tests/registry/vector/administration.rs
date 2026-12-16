use crate::intents::intent_text;

use super::*;

const CLOSE: &str = include_str!("../../../../../../definitions/chewing.glass/interfaces/vector/close.json");
const CLOSE_NONCE: &str = include_str!("../../../../../../definitions/chewing.glass/interfaces/vector/closeNonce.json");
const MIGRATE: &str = include_str!("../../../../../../definitions/chewing.glass/interfaces/vector/migrate.json");
const CLOSE_RECIPE: &str =
    include_str!("../../../../../../definitions/chewing.glass/implementations/vector/account/close.json");
const CLOSE_NONCE_RECIPE: &str =
    include_str!("../../../../../../definitions/chewing.glass/implementations/vector/account/closeNonce.json");
const MIGRATE_RECIPE: &str =
    include_str!("../../../../../../definitions/chewing.glass/implementations/vector/account/migrate.json");

fn plan(setup: &mut Setup, action: &str, inputs: &str) -> Result<Plan, Failure> {
    let slot = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    setup.svm.warp_to_slot(slot.saturating_add(1));
    let interface = format!("vector.{action}");
    let implementation = format!("vector.account.{action}");
    let request = intent_text(&interface, &implementation, inputs);
    let documents = setup.published.compile(&request, &setup.payer.pubkey())?;

    prepare(&setup.svm, &documents).map_err(|error| failure(format!("{error:?}")))
}

#[test]
fn close_sends_the_vector_accounts_lamports_to_the_signed_recipient() {
    let mut setup = Setup::for_definition(CLOSE, CLOSE_RECIPE).unwrap();
    let vector = setup.wallet.address();
    let receiver = setup.recipient;
    let plan = plan(&mut setup, "close", &format!(r#"{{"vector":"{vector}","receiver":"{receiver}"}}"#)).unwrap();
    let balance = lamports(&setup.svm, &vector);
    let transaction = setup.signed(&plan, None).unwrap();

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &vector), 0);
    assert_eq!(lamports(&setup.svm, &receiver), SOL + balance);
}

#[test]
fn close_nonce_sends_the_lane_accounts_lamports_to_the_signed_recipient() {
    let mut setup = Setup::for_definition(CLOSE_NONCE, CLOSE_NONCE_RECIPE).unwrap();
    let nonce = initialize_lane(&mut setup, &Keypair::new()).unwrap();
    let vector = setup.wallet.address();
    let receiver = setup.recipient;
    let inputs = format!(r#"{{"vector":"{vector}","nonce":"{nonce}","receiver":"{receiver}"}}"#);
    let plan = plan(&mut setup, "closeNonce", &inputs).unwrap();
    let balance = lamports(&setup.svm, &nonce);
    let transaction = setup.signed(&plan, None).unwrap();

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &nonce), 0);
    assert_eq!(lamports(&setup.svm, &receiver), SOL + balance);
}

#[test]
fn migrate_binds_the_new_verifier_key_and_scope() {
    let mut setup = Setup::for_definition(MIGRATE, MIGRATE_RECIPE).unwrap();
    let vector = setup.wallet.address();
    let verifier = setup.verifier;
    let key = Keypair::new().pubkey();
    let scope = Address::new_unique();
    let inputs = format!(
        r#"{{"vector":"{vector}","verifier":"{verifier}","key":"{key}","scope":"{scope}","walletIndex":"513"}}"#
    );
    let plan = plan(&mut setup, "migrate", &inputs).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();
    for field in [verifier, key, scope] {
        assert!(statement.text.contains(&field.to_string()));
    }

    assert!(statement.text.contains("wallet index 513"));
    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None).unwrap();
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    let data = setup.svm.get_account(&vector).unwrap().data;
    let header = VectorAccount::load(&data).unwrap();
    let identity = identity(key.as_ref(), VectorScope::Shared(spec_address(&scope)), 513);
    assert_eq!(header.verifier, verifier);
    assert_eq!(data.get(VECTOR_KEY_OFFSET..VECTOR_KEY_OFFSET + identity.len()), Some(identity.as_slice()));
}
