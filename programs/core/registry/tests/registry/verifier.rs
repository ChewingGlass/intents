//! The client's verifier on plans that the planner builds: it renders the message from the
//! transaction and the registry, and lists the instructions that no segment holds. The layout that
//! it reads is one that `execute` refuses to lie about.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{Plan, PlanRequest, Reviewer, VerifyError};
use intents_program_testing::{definitions, prepare_intents, prepare_request, verify, verify_reviewed};
use intents_spec::invocation::execute_args::{ExecuteArgsView, StepView};
use registry::RegistryError;

use crate::intents::{publish_transfer, spec_address, system_transfer, with_steps, Published};
use crate::svm::{failure, funded, send_plan, svm, Failure, SOL};
use intents_spec::wire::DocumentKind;

struct Setup {
    svm: LiteSVM,
    published: Published,
    fee_payer: Keypair,
    from: Keypair,
    to: Keypair,
}

fn setup() -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, definitions::SYSTEM_TRANSFER, true)?;
    let fee_payer = funded(&mut svm, SOL)?;
    let from = funded(&mut svm, 10 * SOL)?;

    Ok(Setup { svm, published, fee_payer, from, to: Keypair::new() })
}

fn intent(setup: &Setup, amount: u64) -> String {
    format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/token.transfer@^1",
  "implementation": "solana.org/system.token.transfer@^1",
  "inputs": {{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }}
}}"#,
        setup.from.pubkey(),
        setup.to.pubkey(),
    )
}

fn plan(setup: &Setup, amounts: &[u64]) -> Result<Plan, Failure> {
    let fee_payer = setup.fee_payer.pubkey();
    let documents = amounts
        .iter()
        .map(|amount| setup.published.compile(&intent(setup, *amount), &fee_payer))
        .collect::<Result<Vec<_>, _>>()?;

    prepare_intents(&setup.svm, &documents.iter().collect::<Vec<_>>()).map_err(|error| failure(format!("{error}")))
}

/// The `execute` names `from` as its principal. The text prints it as `my vault` only for a reviewer
/// who holds it, and for anyone else as its address, with or without a book.
#[test]
fn the_own_label_names_the_principal_only_for_a_reviewer_who_holds_it() {
    let setup = setup().unwrap();
    let plan = plan(&setup, &[SOL]).unwrap();
    let [from, other] = [setup.from.pubkey(), setup.fee_payer.pubkey()].map(|key| spec_address(&key));
    let read = |reviewer: &[intents_spec::Address]| {
        verify_reviewed(&setup.svm, &plan.transaction, &[], Reviewer::of(reviewer)).unwrap().message
    };

    let own = read(&[from]);
    assert!(own.contains("from \"my vault\" to "), "{own}");

    for reviewer in [&[other][..], &[]] {
        let message = read(reviewer);
        assert!(!message.contains("my vault") && message.contains(&setup.from.pubkey().to_string()), "{message}");
    }
}

/// A sponsor pays the fee, and `from` signs as the principal. The request names no reviewer, so the
/// planner prints no own label, and a verifier with no reviewer reads the same message.
#[test]
fn a_fee_sponsored_plan_with_no_reviewer_verifies_with_no_own_label() {
    let setup = setup().unwrap();
    let plan = plan(&setup, &[SOL]).unwrap();
    let verified = verify(&setup.svm, &plan.transaction).unwrap();

    assert!(!plan.message.contains("my vault"), "{}", plan.message);
    assert!(plan.message.contains(&setup.from.pubkey().to_string()), "{}", plan.message);
    assert_eq!(verified.message, plan.message);
}

/// With no declared principal, `execute` names `from`, so the plan takes only the book of `from`. The
/// fee payer's book fails, so its own label `my vault` never prints beside the own label of `from`.
#[test]
fn a_plan_takes_only_the_book_of_the_principal_that_execute_names() {
    let setup = setup().unwrap();
    let fee_payer = setup.fee_payer.pubkey();
    let documents = setup.published.compile(&intent(&setup, SOL), &fee_payer).unwrap();
    let from = spec_address(&setup.from.pubkey());
    let book = intents_registry_client::labels_address(&spec_address(&fee_payer), "").unwrap();
    let request = PlanRequest { labels: Some(book), reviewer: Some(from), ..documents.request() };

    let refused = prepare_request(&setup.svm, &request, Vec::new()).unwrap_err();
    assert!(matches!(refused, intents_planner::PlanError::NotTheSignersBook(named) if named == book), "{refused:?}");
}

/// Step 1 pays `from` from the fee payer and has no principal, and step 2 sends from `from`, so the
/// `execute` names `from`. The planner prints step 1 with the own labels of `from` too, so its
/// message is the one that the verifier reads.
#[test]
fn the_planner_names_the_principal_that_execute_names_in_every_step() {
    let setup = setup().unwrap();
    let fee_payer = setup.fee_payer.pubkey();
    let transfer = |from: &Address, to: &Address| {
        let text = format!(
            r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/token.transfer@^1",
                "implementation":"solana.org/system.token.transfer@^1",
                "inputs":{{"from":"{from}","to":"{to}","mint":"11111111111111111111111111111111","amount":"100000000"}}}}"#
        );

        setup.published.compile(&text, &fee_payer).unwrap()
    };
    let [pay, send] = [transfer(&fee_payer, &setup.from.pubkey()), transfer(&setup.from.pubkey(), &setup.to.pubkey())];
    let from = spec_address(&setup.from.pubkey());
    let request =
        PlanRequest { intents: vec![pay.as_intent(), send.as_intent()], reviewer: Some(from), ..pay.request() };
    let plan = prepare_request(&setup.svm, &request, Vec::new()).unwrap();
    let verified = verify_reviewed(&setup.svm, &plan.transaction, &[], Reviewer::of(&[from])).unwrap();

    assert!(plan.message.contains(&format!("from {fee_payer} to \"my vault\"")), "{}", plan.message);
    assert_eq!(verified.message, plan.message);
}

#[test]
fn renders_the_message_of_a_plan_of_two_intents() {
    let setup = setup().unwrap();
    let plan = plan(&setup, &[SOL, 2 * SOL]).unwrap();

    let verified = verify(&setup.svm, &plan.transaction).unwrap();

    assert_eq!(verified.message, plan.message);
    // One `execute` holds both transfers.
    assert_eq!(verified.intents.iter().map(|intent| intent.verify).collect::<Vec<_>>(), [0, 0]);
    assert_eq!(plan.intents.iter().map(|intent| intent.span.clone()).collect::<Vec<_>>(), [0..1, 0..1]);
    assert_eq!(plan.transaction.instructions.len(), 1);
    assert!(verified.unverified.is_empty());
}

#[test]
fn the_implementation_line_uses_its_own_organization() {
    use crate::fixture::{DocumentTarget, Organization};
    use intents_compiler::Catalog;
    use intents_program_testing::Documents;

    let mut setup = setup().unwrap();
    let publisher = Organization::create(&mut setup.svm, "publisher.example").unwrap();
    let interface_owner = &setup.published.organization;
    let mut catalog = Catalog::default()
        .with_publisher("solana.org", spec_address(&interface_owner.address))
        .with_publisher(&publisher.name, spec_address(&publisher.address))
        .compile_read_interfaces(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../definitions/solana.org/compiled/interfaces"
        )));
    catalog.compile_interface(definitions::TOKEN_TRANSFER).unwrap();
    let source = definitions::SYSTEM_TRANSFER.replace("solana.org/system.token.transfer", "publisher.example/transfer");
    let implementation = catalog.compile_implementation(&source).unwrap().bytes.clone();
    let interface_index = setup.published.accounts.interface_index;
    let index = publisher.index(DocumentKind::Implementation, "transfer");
    publisher.publish(&mut setup.svm, "transfer", &implementation, Some(interface_index)).unwrap();
    let version = DocumentTarget::of(&implementation).unwrap().version;
    interface_owner.approve(&mut setup.svm, &interface_owner.approval(&interface_index, &index), &version).unwrap();
    let text = intent(&setup, SOL).replace("solana.org/system.token.transfer", "publisher.example/transfer");
    let documents = Documents::from_compiled(catalog.compile_intent(&text).unwrap(), &setup.fee_payer.pubkey());
    let plan = prepare_intents(&setup.svm, &[&documents]).unwrap();

    assert!(plan.message.starts_with("publisher.example/transfer@1.0.3\n\n"));
    assert!(!plan.message.contains("Interface:"));
    assert_eq!(verify(&setup.svm, &plan.transaction).unwrap().message, plan.message);
    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();
}

/// An instruction that no segment holds is listed, and the message stays the same.
#[test]
fn lists_an_instruction_outside_every_segment() {
    let setup = setup().unwrap();
    let mut plan = plan(&setup, &[SOL]).unwrap();
    plan.transaction.instructions.push(system_transfer(&setup.fee_payer.pubkey(), &setup.from.pubkey(), 1));

    let verified = verify(&setup.svm, &plan.transaction).unwrap();

    assert_eq!(verified.message, plan.message);
    assert_eq!(verified.unverified, [plan.transaction.instructions.len() - 1]);
}

/// The documents come from the registry's version accounts, so an account in their place that is
/// not one fails.
#[test]
fn refuses_documents_outside_the_registry() {
    let setup = setup().unwrap();
    let mut plan = plan(&setup, &[SOL]).unwrap();
    let verify_position = plan.intents[0].verify.unwrap();
    plan.transaction.instructions[verify_position].accounts[6].address = spec_address(&setup.from.pubkey());

    let refused = verify(&setup.svm, &plan.transaction);

    assert!(matches!(refused, Err(VerifyError::NotAVersion(_))), "{refused:?}");
}

/// The verifier reads the outputs, so `execute` refuses outputs that differ from what it derives.
#[test]
fn execute_refuses_outputs_that_lie() {
    let mut setup = setup().unwrap();
    let plan = plan(&setup, &[SOL]).unwrap();
    let signers = [&setup.fee_payer, &setup.from];

    let other_outputs = with_steps(&plan, |step| StepView { outputs: &[7; 32], ..step }).unwrap();
    let failed = send_plan(&mut setup.svm, &other_outputs, &signers).unwrap_err();
    assert!(failed.is(RegistryError::WrongOutputs), "{failed}");

    send_plan(&mut setup.svm, &plan, &signers).unwrap();
}

/// The fee payer of every `execute` must be the transaction's.
#[test]
fn refuses_a_transaction_that_another_fee_payer_pays() {
    let setup = setup().unwrap();
    let plan = plan(&setup, &[SOL]).unwrap();
    let mut paid_by_another = plan.transaction.clone();
    paid_by_another.fee_payer = spec_address(&Address::new_unique());

    let refused = verify(&setup.svm, &paid_by_another);

    assert!(matches!(refused, Err(VerifyError::WrongFeePayer(_))), "{refused:?}");
}

/// The transaction retains its enforced expiry without a separate text authorization window.
#[test]
fn execute_refuses_an_expired_intent() {
    let mut setup = setup().unwrap();
    let plan = plan(&setup, &[SOL]).unwrap();
    let signers = [&setup.fee_payer, &setup.from];
    let data = &plan.transaction.instructions[plan.intents[0].verify.unwrap()].data;
    let expires_at = ExecuteArgsView::parse(&data[8..]).unwrap().expires_at;
    assert!(!plan.message.contains("Expires:"));

    let clock: Address = "SysvarC1ock11111111111111111111111111111111".parse().unwrap();
    let mut account = setup.svm.get_account(&clock).unwrap();
    account.data[32..40].copy_from_slice(&i64::try_from(expires_at + 1).unwrap().to_le_bytes());
    setup.svm.set_account(clock, account).unwrap();

    let failed = send_plan(&mut setup.svm, &plan, &signers).unwrap_err();
    assert!(failed.is(RegistryError::IntentExpired), "{failed}");
}
