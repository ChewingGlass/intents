use crate::intents::intent_text;

use super::scope::{entry, Scopes};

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
    let terms = PlanTerms { relay_fee: None, issued_at: NOW };

    // The Vector account signs every op here, and the fee payer pays the rent of a `Migrate`.
    setup.planned_with_rent_payer(&[&documents], terms, &setup.payer.pubkey())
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

/// `Migrate` keeps the address, which commits to the first key. Whoever holds that key could create
/// the address again after a `Close`, so the verifier refuses the `Close`.
#[test]
fn close_of_a_migrated_vector_account_is_refused() {
    let mut setup = Setup::for_definition(CLOSE, CLOSE_RECIPE).unwrap();
    let vector = setup.wallet.address();
    migrate_in_place(&mut setup, Keypair::new(), VectorScope::Own).unwrap();

    let receiver = setup.recipient;
    let plan = plan(&mut setup, "close", &format!(r#"{{"vector":"{vector}","receiver":"{receiver}"}}"#)).unwrap();
    let balance = lamports(&setup.svm, &vector);
    let transaction = setup.signed(&plan, None).unwrap();

    let error = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert!(error.is(VectorTextError::MigratedClose), "{error}");
    assert_eq!(lamports(&setup.svm, &vector), balance);
}

/// The seed commits to the whole stored key, scope tail included. A `Migrate` that changes only the
/// scope therefore also makes the `Close` fail.
#[test]
fn close_after_a_migrate_of_the_scope_only_is_refused() {
    let mut setup = Setup::for_definition(CLOSE, CLOSE_RECIPE).unwrap();
    let vector = setup.wallet.address();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![entry("org:chewing.glass", vec![])], 300).unwrap();
    let owner = setup.owner.insecure_clone();
    migrate_in_place(&mut setup, owner, VectorScope::Shared(spec_address(&scope.key))).unwrap();
    setup.scope = Some(scope.key);

    let receiver = setup.recipient;
    let plan = plan(&mut setup, "close", &format!(r#"{{"vector":"{vector}","receiver":"{receiver}"}}"#)).unwrap();
    let balance = lamports(&setup.svm, &vector);
    let transaction = setup.signed(&plan, None).unwrap();

    let error = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert!(error.is(VectorTextError::MigratedClose), "{error}");
    assert_eq!(lamports(&setup.svm, &vector), balance);
}

/// Writes the identity of `owner` under `scope` over the stored one, as `Migrate` does, and keeps
/// the seed.
fn migrate_in_place(setup: &mut Setup, owner: Keypair, scope: VectorScope) -> Result<(), Failure> {
    let vector = setup.wallet.address();
    let mut account = setup.svm.get_account(&vector).ok_or_else(|| failure("missing Vector account".into()))?;
    let identity = identity(owner.pubkey().as_ref(), scope, 0);
    let Some(stored) = account.data.get_mut(VECTOR_KEY_OFFSET..).and_then(|rest| rest.get_mut(..identity.len())) else {
        return Err(failure("the Vector account holds no identity".into()));
    };
    stored.copy_from_slice(&identity);
    setup.svm.set_account(vector, account).map_err(|error| failure(format!("{error:?}")))?;
    setup.owner = owner;

    Ok(())
}

/// `Advance` writes the Vector account, and the instructions sysvar gives each account the flags of
/// the whole transaction. So the `Passthrough` names the Vector account writable, `CloseNonce` names
/// it readonly, and `check_direct_v1` refuses the write that the build does not hold.
#[test]
#[ignore = "check_direct_v1 refuses a direct op whose authority is readonly in the build (DirectDiffers)"]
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
