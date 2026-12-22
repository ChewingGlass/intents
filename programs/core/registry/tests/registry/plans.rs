//! Plans that the planner builds as one `execute`, sent as the planner returns them.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_program_testing::{definitions, prepare, prepare_intents};

use crate::intents::publish_transfer;
use crate::svm::{funded, send_plan, svm, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};

const TEST_BUILDER_PAID_TRANSFER: &str =
    include_str!("../../../../testing/test-builder/fixtures/test-builder-paid-transfer.json");

struct Wallets {
    fee_payer: Keypair,
    from: Keypair,
    to: Keypair,
}

fn wallets(svm: &mut LiteSVM) -> Result<Wallets, Failure> {
    Ok(Wallets { fee_payer: funded(svm, SOL)?, from: funded(svm, 10 * SOL)?, to: Keypair::new() })
}

/// A transfer of `amount` lamports from `from` to `to`, with the registry's checks on.
fn intent(implementation: &str, wallets: &Wallets, amount: u64) -> String {
    format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/{implementation}@^1",
  "inputs": {{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }}
}}"#,
        wallets.from.pubkey(),
        wallets.to.pubkey(),
    )
}

/// One `execute` holds both steps, and each step builds its own transfer.
#[test]
fn verifies_a_plan_of_two_intents() {
    let mut svm = svm().unwrap();
    let published = publish_transfer(&mut svm, definitions::SYSTEM_TRANSFER, true).unwrap();
    let wallets = wallets(&mut svm).unwrap();
    let first =
        published.compile(&intent("system.token.transfer", &wallets, SOL), &wallets.fee_payer.pubkey()).unwrap();
    let second =
        published.compile(&intent("system.token.transfer", &wallets, 2 * SOL), &wallets.fee_payer.pubkey()).unwrap();

    let plan = prepare_intents(&svm, &[&first, &second]).unwrap();
    let spans: Vec<_> = plan.intents.iter().map(|intent| (intent.verify, intent.span.clone())).collect();
    assert_eq!(spans, [(Some(0), 0..1), (Some(0), 0..1)]);
    assert_eq!(plan.intents.iter().map(|intent| intent.built.len()).collect::<Vec<_>>(), [1, 1]);

    send_plan(&mut svm, &plan, &[&wallets.fee_payer, &wallets.from]).unwrap();

    assert_eq!(svm.get_account(&wallets.to.pubkey()).map(|account| account.lamports), Some(3 * SOL));
}

/// The builder hashes the rent payer's address in place of the placeholder, both when another
/// wallet pays the rent and when the sender does, so its address also stands as an input.
#[test]
fn verifies_a_builder_that_names_the_rent_payer() {
    let mut svm = svm().unwrap();
    let published = publish_transfer(&mut svm, TEST_BUILDER_PAID_TRANSFER, true).unwrap();
    let wallets = wallets(&mut svm).unwrap();
    let intent = intent("test-builder-paid-transfer", &wallets, SOL);

    let other_payer = published.compile(&intent, &wallets.fee_payer.pubkey()).unwrap();
    let plan = prepare(&svm, &other_payer).unwrap();
    send_plan(&mut svm, &plan, &[&wallets.fee_payer, &wallets.from]).unwrap();

    let sender_pays = published.compile(&intent, &wallets.from.pubkey()).unwrap();
    let plan = prepare(&svm, &sender_pays).unwrap();
    send_plan(&mut svm, &plan, &[&wallets.from]).unwrap();

    assert_eq!(svm.get_account(&wallets.to.pubkey()).map(|account| account.lamports), Some(2 * SOL));
}

/// The first step creates an account that its builder creates only when it does not exist. The
/// second step names the same account, and its builder reads the account that the first step wrote.
#[test]
fn a_later_builder_reads_what_the_earlier_step_wrote() {
    let mut svm = svm().unwrap();
    let published = publish_transfer(&mut svm, TEST_BUILDER_PAID_TRANSFER, true).unwrap();
    let wallets = wallets(&mut svm).unwrap();
    let transfer = |amount: u64| {
        let intent = intent("test-builder-paid-transfer", &wallets, amount);
        published.compile(&intent, &wallets.fee_payer.pubkey()).unwrap()
    };
    let plan = prepare_intents(&svm, &[&transfer(SOL), &transfer(2 * SOL)]).unwrap();
    let built = plan.intents.iter().map(|intent| intent.built.len()).collect::<Vec<_>>();
    assert_eq!(built, [2, 1]);

    let sent = send_plan(&mut svm, &plan, &[&wallets.fee_payer, &wallets.from]).unwrap();

    assert_eq!(svm.get_account(&wallets.to.pubkey()).map(|account| account.lamports), Some(3 * SOL));
    let system_calls =
        sent.logs.iter().filter(|log| log.starts_with("Program 11111111111111111111111111111111 invoke"));
    assert_eq!(system_calls.count(), 3);
}

/// The receiver's token account exists, so the idempotent create creates nothing. The planner and
/// `execute` both accept it.
#[test]
fn verifies_an_spl_transfer_to_an_existing_token_account() {
    let mut svm = svm().unwrap();
    let published = publish_transfer(&mut svm, definitions::SPL_TOKEN_TRANSFER, true).unwrap();
    let wallets = wallets(&mut svm).unwrap();
    let mint = Keypair::new().pubkey();
    let source = associated_token_account(&wallets.from.pubkey(), &mint);
    let destination = associated_token_account(&wallets.to.pubkey(), &mint);
    set_mint(&mut svm, &mint, 6).unwrap();
    set_token_account(&mut svm, &source, &mint, &wallets.from.pubkey(), 500_000_000).unwrap();
    set_token_account(&mut svm, &destination, &mint, &wallets.to.pubkey(), 0).unwrap();

    let intent = intent("splToken.transfer", &wallets, 100_000_000)
        .replace("11111111111111111111111111111111", &mint.to_string())
        .replace(r#""amount": "100000000" }"#, r#""amount": "100000000", "memo": null }"#);
    let documents = published.compile(&intent, &wallets.fee_payer.pubkey()).unwrap();
    let plan = prepare(&svm, &documents).unwrap();

    send_plan(&mut svm, &plan, &[&wallets.fee_payer, &wallets.from]).unwrap();

    assert_eq!(token_amount(&svm, &destination), Some(100_000_000));
}
