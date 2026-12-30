//! The wallet's system wallet pays the rent of the accounts that its text creates, up to the rent
//! cap that the text states in its `Rent:` line. The relayer pays only the network fee.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    reason = "the helpers panic like the tests that call them"
)]

use intents_check_call::relay_payer::vector_fee;
use intents_registry_client as registry_client;
use intents_render::sol;
use intents_spec::invocation::execute_args::ExecuteArgsView;

use super::host::{programs, relayed, send_decoded};
use super::*;

pub(super) const LABELS_ADD_INTERFACE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/interfaces/labels/add.json");
pub(super) const LABELS_ADD: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/labels/add.json");
const RELAY_FEE: u64 = 1_000;
const NETWORK_FEE: u64 = 5_000;

fn setup() -> Setup {
    let mut setup = Setup::for_definition(LABELS_ADD_INTERFACE, LABELS_ADD).unwrap();
    let system = setup.wallet.system_address();
    setup.svm.airdrop(&system, SOL).unwrap();

    setup
}

/// A plan that adds `label` for `address` to the system wallet's own book, with the system wallet
/// as the rent payer and the principal. `book` names the hinted entries that the text may print.
pub(super) fn add_label(
    setup: &Setup,
    address: &Address,
    label: &str,
    book: Option<intents_spec::Address>,
    relay_fee: Option<NonZeroU64>,
) -> Result<Plan, Failure> {
    let wallet = setup.wallet.system_address();
    let request = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/labels.add@^1",
            "implementation":"solana.org/intents.labels.add@^1",
            "inputs":{{"owner":"{wallet}","addresses":["{address}"],"labels":["{label}"],"kinds":["wallet"]}}}}"#
    );
    let documents = setup.published.compile(&request, &setup.payer.pubkey())?.with_rent_payer(&wallet);
    let request = intents_planner::PlanRequest {
        labels: book,
        principal: Some(spec_address(&wallet)),
        reviewer: Some(spec_address(&wallet)),
        issued_at: NOW,
        relay_fee,
        ..documents.request()
    };

    intents_program_testing::prepare_request(&setup.svm, &request, Vec::new())
        .map_err(|error| failure(format!("{error:?}")))
}

pub(super) fn book_of(setup: &Setup) -> Address {
    let owner = spec_address(&setup.wallet.system_address());

    Address::new_from_array(registry_client::labels_address(&owner, "").unwrap().0)
}

fn rent_cap(plan: &Plan) -> u64 {
    let data = plan.transaction.instructions.iter().find_map(|ix| ix.data.strip_prefix(&intents_spec::EXECUTE[..]));
    let args = ExecuteArgsView::parse(data.unwrap()).unwrap();

    args.steps[0].rent_cap
}

/// The text's lines from its `Rent:` line to the end.
fn trailing_lines(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|line| line.starts_with("Rent: ")).unwrap();

    lines[at..].iter().map(|line| line.split_once(": ").map_or(*line, |(name, _)| name)).collect()
}

#[test]
fn a_relayed_label_lands_and_the_system_wallet_pays_the_rent() {
    let mut setup = setup();
    let (relayer, system) = (setup.payer.pubkey(), setup.wallet.system_address());
    let plan = add_label(&setup, &Address::new_unique(), "Bob", None, NonZeroU64::new(RELAY_FEE)).unwrap();
    let transaction = relayed(&setup, &plan).unwrap();
    assert_eq!(vector_fee(&transaction, programs(&setup), &spec_address(&relayer)), Ok(RELAY_FEE));

    let (relayer_before, system_before) = (lamports(&setup.svm, &relayer), lamports(&setup.svm, &system));
    send_decoded(&mut setup, &transaction).unwrap();
    let rent = lamports(&setup.svm, &book_of(&setup));

    assert!(rent > 0 && rent <= rent_cap(&plan));
    assert_eq!(system_before - lamports(&setup.svm, &system), rent + RELAY_FEE, "the wallet pays the rent and the fee");
    assert_eq!(
        relayer_before + RELAY_FEE - lamports(&setup.svm, &relayer),
        NETWORK_FEE,
        "the relayer loses the network fee less the relay payment, and pays no rent"
    );
}

#[test]
fn the_signed_text_states_the_rent_before_the_relay_and_the_network_lines() {
    let setup = setup();
    let plan = add_label(&setup, &Address::new_unique(), "Bob", None, None).unwrap();
    let line = format!("Rent: up to {} SOL", sol(rent_cap(&plan)));

    let direct = setup.prepare(&plan, None).unwrap().text;
    assert!(direct.contains(&format!("\n\n{line}\nValid: ")), "{direct}");
    assert_eq!(trailing_lines(&direct), ["Rent", "Valid", "Network", "Nonce"]);

    let paid = add_label(&setup, &Address::new_unique(), "Bob", None, NonZeroU64::new(RELAY_FEE)).unwrap();
    let relayed = setup.prepare(&paid, None).unwrap().text;
    assert!(relayed.contains(&format!("\n\n{line}\nRelay: ")), "{relayed}");
    assert_eq!(trailing_lines(&relayed), ["Rent", "Relay", "Valid", "Network", "Nonce"]);
}

/// Only the system wallet pays a rent that the line states, so the line names no payer, also when
/// the book labels the system wallet.
#[test]
fn the_rent_line_names_no_payer() {
    let mut setup = setup();
    let system = setup.wallet.system_address();
    let first = add_label(&setup, &system, "Bunker 0", None, None).unwrap();
    let statement = setup.prepare(&first, None).unwrap();
    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None).unwrap();
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();

    let book = Some(spec_address(&book_of(&setup)));
    let second = add_label(&setup, &Address::new_unique(), "Bob", book, None).unwrap();
    let text = setup.prepare(&second, None).unwrap().text;

    let line = format!("\n\nRent: up to {} SOL\nValid: ", sol(rent_cap(&second)));
    assert!(text.contains(&line), "{text}");
}

#[test]
fn a_span_that_costs_more_rent_than_the_signed_cap_fails() {
    let mut setup = setup();
    let system = setup.wallet.system_address();
    let mut plan = add_label(&setup, &Address::new_unique(), "Bob", None, None).unwrap();
    let cap = rent_cap(&plan);
    let execute = plan.transaction.instructions.iter_mut().find(|ix| ix.data.starts_with(&intents_spec::EXECUTE));
    let data = &mut execute.unwrap().data;
    let at = data.windows(8).position(|window| window == cap.to_le_bytes()).unwrap();
    data[at..at + 8].copy_from_slice(&(cap - 1).to_le_bytes());
    assert_eq!(rent_cap(&plan), cap - 1);

    let transaction = setup.signed(&plan, None).unwrap();
    let before = lamports(&setup.svm, &system);
    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();

    assert!(failed.is(registry::RegistryError::PostconditionFailed), "{failed}");
    assert_eq!(lamports(&setup.svm, &system), before);
    assert!(setup.svm.get_account(&book_of(&setup)).is_none());
}
