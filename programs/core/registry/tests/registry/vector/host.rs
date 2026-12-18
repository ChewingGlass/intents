use intents_check_call::relay_payer::{vector_fee, RELAY_BUDGET};
use intents_check_call::vector::{bind_message, derive_wallet, VectorPrograms, VectorTransaction};
use intents_message::{MessageVersion, WireMessage};
use intents_planner::Transaction;
use intents_program_testing::send_v1_transaction;
use intents_spec::registry::vector_identity::VectorIdentityTail;

use super::*;

pub(super) fn programs(setup: &Setup) -> VectorPrograms {
    setup.programs()
}

/// The relay transaction that the service submits for `plan`, whose `execute` pays the relay fee,
/// as the gateway decodes it. The owner signs its text.
pub(super) fn relayed(setup: &Setup, plan: &Plan) -> Result<Transaction, Failure> {
    relayed_with_priority_fee(setup, plan, 0)
}

/// [`relayed`] with `priority_fee_lamports`, which Vector's nonce binds with the rest of the message.
pub(super) fn relayed_with_priority_fee(
    setup: &Setup,
    plan: &Plan,
    priority_fee_lamports: u64,
) -> Result<Transaction, Failure> {
    let call = relay_call(setup, plan)?;

    relay_transaction(setup, &call, priority_fee_lamports, |_| {})
}

/// The Vector transaction of `plan`, with the owner's signature inline.
pub(super) fn relay_call(setup: &Setup, plan: &Plan) -> Result<VectorTransaction, Failure> {
    setup.prepare(plan, None).map(|statement| statement.inline)
}

/// The owner signs the text of `call`. `edit` changes the signed transaction before the nonce binds it.
pub(super) fn relay_transaction(
    setup: &Setup,
    call: &VectorTransaction,
    priority_fee_lamports: u64,
    edit: impl FnOnce(&mut Transaction),
) -> Result<Transaction, Failure> {
    let signature = setup.owner.sign_message(call.text.signed.as_bytes());

    signed_relay(setup, call, signature.as_ref(), priority_fee_lamports, edit)
}

/// [`relay_transaction`] with the owner's `signature`, of any scheme.
pub(super) fn signed_relay(
    setup: &Setup,
    call: &VectorTransaction,
    signature: &[u8],
    priority_fee_lamports: u64,
    edit: impl FnOnce(&mut Transaction),
) -> Result<Transaction, Failure> {
    let mut transaction = call.signed_transaction(signature).map_err(failure)?;
    transaction.budget = RELAY_BUDGET;
    transaction.priority_fee_lamports = priority_fee_lamports;
    edit(&mut transaction);

    let decoded = as_relayed(setup, &transaction)?;
    bind_message(&mut transaction, &decoded, &spec_address(&setup.verifier), &call.nonce).map_err(failure)?;

    as_relayed(setup, &transaction)
}

/// `transaction` as the gateway reads it: a v1 message, whose config holds the budget.
pub(super) fn as_relayed(setup: &Setup, transaction: &Transaction) -> Result<Transaction, Failure> {
    let message = WireMessage::compile(transaction, setup.svm.latest_blockhash(), MessageVersion::V1, &[])
        .map_err(|error| failure(error.to_string()))?;

    message.decode(&[]).map_err(|error| failure(error.to_string()))
}

/// Sends the decoded `transaction` as the v1 transaction that the gateway read.
pub(super) fn send_decoded(setup: &mut Setup, transaction: &Transaction) -> Result<TransactionMetadata, Failure> {
    let payer = setup.payer.insecure_clone();
    let sent = send_v1_transaction(&mut setup.svm, transaction, &[&payer]);
    setup.svm.expire_blockhash();

    sent.map_err(send_failure)
}

#[test]
fn the_offchain_planner_lands_a_relay_send() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let programs = programs(&setup);
    let vector = setup.wallet.address();
    let system = setup.wallet.system_address();
    let derived = derive_wallet(
        &programs.core,
        &programs.ed25519,
        setup.owner.pubkey().as_ref(),
        VectorIdentityTail { scope: VectorScope::Own, index: 0 },
    )
    .unwrap();
    assert_eq!(derived.vector, spec_address(&vector));
    assert_eq!(derived.system, spec_address(&system));

    setup.svm.airdrop(&system, 3 * SOL).unwrap();
    let plan =
        setup.paid_plan("system.token.transfer", system, Address::default(), SOL, NonZeroU64::new(1_000)).unwrap();
    let decoded = relayed(&setup, &plan).unwrap();
    let payer = spec_address(&setup.payer.pubkey());
    assert_eq!(vector_fee(&decoded, programs, &payer), Ok(1_000));

    send_decoded(&mut setup, &decoded).unwrap();
    assert_eq!(lamports(&setup.svm, &system), 1_999_999_000);
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
}
