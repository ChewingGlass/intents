use crate::intents::intent_text;

use super::pause::set_paused;
use super::scope::{entry, Scopes};

use super::*;

const CLOSE: &str = include_str!("../../../../../../definitions/solana.org/compiled/interfaces/vector/close.json");
const CLOSE_NONCE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/interfaces/vector/closeNonce.json");
const MIGRATE: &str = include_str!("../../../../../../definitions/solana.org/compiled/interfaces/vector/migrate.json");
const CLOSE_RECIPE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/vector/account/close.json");
const CLOSE_NONCE_RECIPE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/vector/account/closeNonce.json");
const MIGRATE_RECIPE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/vector/account/migrate.json");

const WITHDRAW_RECIPE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/vector/account/withdraw.json");

fn plan(setup: &mut Setup, action: &str, inputs: &str) -> Result<Plan, Failure> {
    plan_op(setup, &format!("vector.{action}"), &format!("vector.account.{action}"), inputs)
}

fn plan_op(setup: &mut Setup, interface: &str, implementation: &str, inputs: &str) -> Result<Plan, Failure> {
    let slot = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    setup.svm.warp_to_slot(slot.saturating_add(1));
    let request = intent_text(interface, implementation, inputs);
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
    scope.create(&mut setup, vec![entry("org:solana.org", vec![])], 300).unwrap();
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
    let Some(stored) = account.data.get_mut(IDENTITY_OFFSET..).and_then(|rest| rest.get_mut(..identity.len())) else {
        return Err(failure("the Vector account holds no identity".into()));
    };
    stored.copy_from_slice(&identity);
    setup.svm.set_account(vector, account).map_err(|error| failure(format!("{error:?}")))?;
    setup.owner = owner;

    Ok(())
}

/// `Advance` writes the Vector account, so the `Passthrough` names it writable, and `CloseNonce`
/// builds it readonly. `check_direct_v1` lets the authority gain the writable flag.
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
    assert_eq!(data.get(IDENTITY_OFFSET..IDENTITY_OFFSET + identity.len()), Some(identity.as_slice()));
}

/// Each way to move SOL or control out of the Vector account waits for the end of a pause.
#[test]
fn a_pause_refuses_each_exit_until_it_ends() {
    let close = Setup::for_definition(CLOSE, CLOSE_RECIPE).unwrap();
    let vector = close.wallet.address();
    let receiver = close.recipient;
    let close_inputs = format!(r#"{{"vector":"{vector}","receiver":"{receiver}"}}"#);

    let mut close_nonce = Setup::for_definition(CLOSE_NONCE, CLOSE_NONCE_RECIPE).unwrap();
    let nonce = initialize_lane(&mut close_nonce, &Keypair::new()).unwrap();
    let nonce_inputs = format!(r#"{{"vector":"{vector}","nonce":"{nonce}","receiver":"{receiver}"}}"#);

    let migrate = Setup::for_definition(MIGRATE, MIGRATE_RECIPE).unwrap();
    let [key, scope] = [Keypair::new(), Keypair::new()].map(|key| key.pubkey());
    let migrate_inputs =
        format!(r#"{{"vector":"{vector}","verifier":"{VERIFIER}","key":"{key}","scope":"{scope}","walletIndex":"0"}}"#);

    let mut withdraw = Setup::new(WITHDRAW_RECIPE).unwrap();
    withdraw.svm.airdrop(&vector, SOL).unwrap();
    let native = Address::default();
    let withdraw_inputs = format!(r#"{{"from":"{vector}","to":"{receiver}","mint":"{native}","amount":"{SOL}"}}"#);

    let exits = [
        (close, "vector.close", "vector.account.close", close_inputs),
        (close_nonce, "vector.closeNonce", "vector.account.closeNonce", nonce_inputs),
        (migrate, "vector.migrate", "vector.account.migrate", migrate_inputs),
        (withdraw, "token.transfer", "vector.account.withdraw", withdraw_inputs),
    ];
    for (mut setup, interface, implementation, inputs) in exits {
        let plan = plan_op(&mut setup, interface, implementation, &inputs).unwrap();
        let exit = setup.signed(&plan, None).unwrap();
        let [pause, resume] = [true, false].map(|paused| set_paused(setup.pause, paused, &setup.payer));

        send(&mut setup.svm, &[pause], &[&setup.payer]).unwrap();
        let refused = send(&mut setup.svm, &exit, &[&setup.payer]).unwrap_err();
        assert_eq!(refused.error, verify_error(VectorTextError::Paused), "{implementation}: {refused}");

        send(&mut setup.svm, &[resume], &[&setup.payer]).unwrap();
        send(&mut setup.svm, &exit, &[&setup.payer]).unwrap();
    }
}
