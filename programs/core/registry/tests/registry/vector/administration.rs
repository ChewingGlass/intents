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

/// Gives the wallet's own scope a restriction of another rule with an `in label book` limit, so the
/// planner names the wallet's own book in the call, and writes that book with `labels`, sorted.
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "a fixture panics like the test that calls it"
)]
fn limit_to_the_book(setup: &mut Setup, labels: &[(Address, &str)]) {
    use intents_spec::registry::labels::{KindV1, LabelV1, LabelsHeaderV1, LABELS_DISCRIMINATOR, OWN_BOOK_NAME_HASH};
    use intents_spec::registry::scope::{EntryEffect, ScopeEntry, ScopeLimit, ScopeOp, SCOPE_HEADER_LEN};
    use intents_spec::wire::{Checked, Reserved};

    let system = setup.wallet.system_address();
    let scope = own_scope::address(&system);
    let mut account = setup.svm.get_account(&scope).unwrap();
    let rule = "interface:solana.org/token.transfer@^1";
    let mut restriction = <ScopeEntry as bytemuck::Zeroable>::zeroed();
    restriction.key = [0xee; 32];
    restriction.rule[..rule.len()].copy_from_slice(rule.as_bytes());
    restriction.rule_len = u8::try_from(rule.len()).unwrap();
    restriction.effect = Checked::new(EntryEffect::Restrict);
    restriction.limit_count = 1;
    restriction.limits[0] = ScopeLimit {
        input: solana_sha256_hasher::hash(b"to").to_bytes(),
        value: intents_spec::registry::labels::BookLimit("wallet").value().unwrap(),
        op: Checked::new(ScopeOp::InLabelBook),
        value_type: Checked::from_bytes([intents_spec::BaseType::Address.into(), 0]),
        reserved: Reserved::ZERO,
    };
    let count_at = SCOPE_HEADER_LEN - 4;
    let count = u32::from_le_bytes(account.data[count_at..SCOPE_HEADER_LEN].try_into().unwrap()) + 1;
    account.data[count_at..SCOPE_HEADER_LEN].copy_from_slice(&count.to_le_bytes());
    account.data.extend_from_slice(bytemuck::bytes_of(&restriction));
    account.lamports = setup.svm.minimum_balance_for_rent_exemption(account.data.len());
    setup.svm.set_account(scope, account).unwrap();

    let owner = spec_address(&system);
    let mut entries: Vec<LabelV1> = labels
        .iter()
        .map(|(address, label)| LabelV1::new(spec_address(address), intents_spec::wire::Index::new(0), label))
        .collect::<Result<_, _>>()
        .unwrap();
    entries.sort_by_key(|entry| entry.address.0);
    let header = LabelsHeaderV1 {
        authority: owner,
        owner,
        name_hash: OWN_BOOK_NAME_HASH,
        kind_count: 1,
        ..LabelsHeaderV1::default()
    };
    let tail = [bytemuck::bytes_of(&KindV1::new("wallet").unwrap()), bytemuck::cast_slice(&entries)].concat();
    let length = u32::try_from(tail.len()).unwrap().to_le_bytes();
    let data = [&LABELS_DISCRIMINATOR[..], bytemuck::bytes_of(&header), &length, &tail].concat();
    let book = intents_registry_client::labels_address(&owner, "").unwrap();
    let lamports = setup.svm.minimum_balance_for_rent_exemption(data.len());
    let book_account =
        solana_account::Account { lamports, data, owner: registry::ID, executable: false, rent_epoch: 0 };
    setup.svm.set_account(Address::new_from_array(book.0), book_account).unwrap();
}

/// The Vector account signs a close, and the system wallet's scope limits an input to its own book.
/// The call names that book, so the registry prints its labels, and the planned text prints them too.
#[test]
fn a_vector_account_op_under_a_book_limit_prints_the_books_labels() {
    let mut setup = Setup::for_definition(CLOSE, CLOSE_RECIPE).unwrap();
    let vector = setup.wallet.address();
    let receiver = setup.recipient;
    limit_to_the_book(&mut setup, &[(receiver, "Savings")]);

    let plan = plan(&mut setup, "close", &format!(r#"{{"vector":"{vector}","receiver":"{receiver}"}}"#)).unwrap();
    let book = intents_registry_client::labels_address(&spec_address(&setup.wallet.system_address()), "").unwrap();
    assert_eq!(plan.intents[0].labels.as_ref().map(|labels| labels.book), Some(book));
    let statement = setup.prepare(&plan, None).unwrap();
    assert!(
        statement.text.contains("Savings") && !statement.text.contains(&receiver.to_string()),
        "{}",
        statement.text
    );

    let balance = lamports(&setup.svm, &vector);
    let transaction = setup.signed(&plan, None).unwrap();
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &receiver), SOL + balance);
}
