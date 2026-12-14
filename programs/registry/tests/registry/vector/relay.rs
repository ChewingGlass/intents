//! The shapes of the attacks on a relayer that pays the fee of a Vector transaction, one test each.
//! Each shape is refused, so a change that lets one through fails here.
//!
//! | Shape | Refused by |
//! | :-- | :-- |
//! | A relayed intent spends the relayer's lamports | `VectorCall`, the gateway (`vector_fee`), Verify |
//! | A relayed intent makes the relayer pay its rent | `vector_fee`. Onchain, the registry limits it to the rent. |
//! | A relayed transaction makes the relayer pay a priority fee | `vector_fee` |
//! | A relayed transaction requests more compute than the relay's bound | `vector_fee` |

use sdp_intents_check_call::relay_payer::{vector_fee, RELAY_BUDGET, RELAY_COMPUTE_UNIT_LIMIT};
use sdp_intents_planner::Transaction;

use super::host::{as_relayed, programs, relayed, relayed_with_priority_fee, send_decoded};
use super::*;

const RELAY_FEE: u64 = 1_000;
const NETWORK_FEE: u64 = 5_000;

fn relay_fee() -> Option<NonZeroU64> {
    NonZeroU64::new(RELAY_FEE)
}

fn gateway(setup: &Setup, transaction: &Transaction) -> Result<u64, &'static str> {
    vector_fee(transaction, programs(setup), &spec_address(&setup.payer.pubkey()))
}

/// The fixture's signed `instructions` as the relay that the gateway reads, with the relay's budget.
fn fixture_relay(setup: &Setup, instructions: &[Instruction]) -> Result<Transaction, Failure> {
    let instructions = instructions.iter().map(planner_instruction).collect();
    let transaction = Transaction {
        fee_payer: spec_address(&setup.payer.pubkey()),
        instructions,
        budget: RELAY_BUDGET,
        priority_fee_lamports: 0,
    };

    as_relayed(setup, &transaction)
}

fn planner_instruction(instruction: &Instruction) -> sdp_intents_planner::Instruction {
    let meta = |meta: &AccountMeta| sdp_intents_planner::AccountMeta {
        address: spec_address(&meta.pubkey),
        role: sdp_intents_spec::AccountRole::new(meta.is_writable, meta.is_signer),
    };

    sdp_intents_planner::Instruction {
        program: spec_address(&instruction.program_id),
        accounts: instruction.accounts.iter().map(meta).collect(),
        data: instruction.data.clone(),
    }
}

/// The error of a Verify that comes after the relay's ComputeBudget instructions.
fn failed_verify(transaction: &Transaction, error: &str) -> String {
    let verify = transaction.instructions.iter().take_while(|ix| ix.is_budget()).count();

    format!("InstructionError({verify}, {error})")
}

/// The owner signs a SOL transfer from the relayer's fee payer to a thief. The relayer signs the
/// transaction as its fee payer, and its signature would reach the transfer. The fixture builds
/// the transaction without the planner's signer inputs, as an attacker can.
#[test]
fn a_relayed_intent_spends_the_relayers_lamports() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let relayer = setup.payer.pubkey();
    let thief = setup.recipient;
    let mut plan = setup.plan("system.token.transfer", relayer, Address::default(), SOL.div_euclid(2)).unwrap();
    let refused = relayed(&setup, &plan, RELAY_FEE).unwrap_err();
    assert_eq!(refused.error, "the signer input `from` names an account that exists, so no new key signs for it");

    plan.intents[0].signer_inputs.clear();
    let statement = setup.prepare_with_relay(&plan, None, relay_fee()).unwrap();
    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = fixture_relay(&setup, &statement.instructions(signature.as_ref(), None).unwrap()).unwrap();
    assert_eq!(gateway(&setup, &transaction), Err("the relay payer appears inside the primary span"));

    let (before, thief_before) = (lamports(&setup.svm, &relayer), lamports(&setup.svm, &thief));
    let failed = send_decoded(&mut setup, &transaction).unwrap_err();
    assert_eq!(failed.error, failed_verify(&transaction, "InvalidInstructionData"));
    assert_eq!(before - lamports(&setup.svm, &relayer), NETWORK_FEE);
    assert_eq!(lamports(&setup.svm, &thief), thief_before);
}

/// The owner signs a token transfer from the system wallet to a new recipient, with the relayer as
/// the rent payer, so the relayer's signature funds the recipient's token account. The gateway
/// refuses it. Sent anyway, the registry lets the relayer pay only that account's rent.
#[test]
fn a_relayed_intent_makes_the_relayer_pay_its_rent() {
    let mut setup = Setup::new(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let relayer = setup.payer.pubkey();
    let wallet = setup.wallet.system_address();
    let mint = Address::new_unique();
    let recipient_account = associated_token_account(&setup.recipient, &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &associated_token_account(&wallet, &mint), &mint, &wallet, 1_000).unwrap();
    setup.svm.airdrop(&wallet, SOL).unwrap();
    let plan = setup.plan("splToken.transfer", wallet, mint, 10).unwrap();
    let transaction = relayed(&setup, &plan, RELAY_FEE).unwrap();
    assert_eq!(gateway(&setup, &transaction), Err("the relay payer appears inside the primary span"));

    let before = lamports(&setup.svm, &relayer);
    send_decoded(&mut setup, &transaction).unwrap();
    let rent = lamports(&setup.svm, &recipient_account);
    assert_eq!(token_amount(&setup.svm, &recipient_account), Some(10));
    assert_eq!(before + RELAY_FEE - lamports(&setup.svm, &relayer), NETWORK_FEE + rent);
}

/// The client that builds a relay sets its priority fee before Vector's nonce binds the message.
/// The relayer pays that fee when it signs, and no program refuses it.
#[test]
fn a_relayed_transaction_makes_the_relayer_pay_a_priority_fee() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let relayer = setup.payer.pubkey();
    let wallet = setup.wallet.system_address();
    setup.svm.airdrop(&wallet, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", wallet, Address::default(), SOL).unwrap();
    assert_eq!(gateway(&setup, &relayed(&setup, &plan, RELAY_FEE).unwrap()), Ok(RELAY_FEE));

    let priority_fee = SOL.div_euclid(10);
    let priced = relayed_with_priority_fee(&setup, &plan, RELAY_FEE, priority_fee).unwrap();
    assert_eq!(priced.priority_fee_lamports, priority_fee);
    assert_eq!(gateway(&setup, &priced), Err("a Vector relay pays no priority fee"));

    let before = lamports(&setup.svm, &relayer);
    send_decoded(&mut setup, &priced).unwrap();
    assert_eq!(before + RELAY_FEE - lamports(&setup.svm, &relayer), NETWORK_FEE + priority_fee);
}

#[test]
fn a_relayed_transaction_requests_at_most_the_relays_compute() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let wallet = setup.wallet.system_address();
    setup.svm.airdrop(&wallet, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", wallet, Address::default(), SOL).unwrap();
    let relay = relayed(&setup, &plan, RELAY_FEE).unwrap();
    let with_budget = |budget| as_relayed(&setup, &Transaction { budget, ..relay.clone() }).unwrap();

    let oversized =
        with_budget(sdp_intents_planner::Budget { compute_unit_limit: RELAY_COMPUTE_UNIT_LIMIT + 1, ..RELAY_BUDGET });
    assert_eq!(gateway(&setup, &oversized), Err("the Vector relay compute unit limit exceeds its bound"));
    let unset = with_budget(sdp_intents_planner::Budget { compute_unit_limit: 0, ..RELAY_BUDGET });
    assert_eq!(gateway(&setup, &unset), Err("a Vector relay sets a compute unit limit"));
    let loaded = with_budget(sdp_intents_planner::Budget { loaded_accounts_data_size_limit: 1, ..RELAY_BUDGET });
    assert_eq!(gateway(&setup, &loaded), Err("a Vector relay requests the largest loaded accounts data limit"));
    let maximum = with_budget(sdp_intents_planner::Budget::MAXIMUM);
    assert_eq!(gateway(&setup, &maximum), Err("the Vector relay compute unit limit exceeds its bound"));

    let landed = send_decoded(&mut setup, &relay).unwrap();
    assert!(landed.compute_units_consumed < u64::from(RELAY_COMPUTE_UNIT_LIMIT));
}
