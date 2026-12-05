//! `verify_intent` for a remote recipe. Nothing rebuilds the endpoint's instructions, so the tests
//! show what still holds: each program is one that `invokesOnly` lists, each role is what the plan
//! states, and the assertions bound what leaves the sender.

use anchor_v2_testing::{Keypair, Signer};
use registry::RegistryError;
use sdp_intents_planner::{Plan, PlanError, RemoteAnswer, VerifiedProvider};
use sdp_intents_program_testing::prepare_answering;

use crate::intents::{publish_transfer, spec_address, system_transfer, Published};
use crate::svm::{failure, funded, send_plan, svm, Failure, SOL};

/// `token.transfer` of SOL by an endpoint. The implementation adds the recipient's inflow, because the
/// interface does not promise it, and only the postconditions hold for a remote recipe.
const IMPLEMENTATION: &str = r#"{
  "spec": "sdp-intents@1.0",
  "kind": "implementation",
  "id": "chewing.glass/remote-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "applies": [{ "value": "{inputs.mint}", "equals": "11111111111111111111111111111111" }],
  "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to} by an endpoint; memo {inputs.memo}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions" },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111"], "message": "only System instructions run" },
    { "inflow": { "to": "{inputs.to}", "mint": "{inputs.mint}", "min": "{inputs.amount}" },
      "message": "{inputs.to} receives at least {inputs.amount}" }
  ]
}"#;

const MEMO_PROGRAM: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";

struct Setup {
    svm: anchor_v2_testing::litesvm::LiteSVM,
    published: Published,
    fee_payer: Keypair,
    from: Keypair,
    to: Keypair,
}

fn setup() -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, IMPLEMENTATION, true)?;
    let fee_payer = funded(&mut svm, SOL)?;
    let from = funded(&mut svm, 10 * SOL)?;

    Ok(Setup { svm, published, fee_payer, from, to: Keypair::new() })
}

fn intent(setup: &Setup, amount: u64) -> String {
    format!(
        r#"{{
  "spec": "sdp-intents@1.0",
  "kind": "intent",
  "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/remote-transfer@^1",
  "inputs": {{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }}
}}"#,
        setup.from.pubkey(),
        setup.to.pubkey(),
    )
}

/// The plan of a transfer of `amount`, with `answer` as the endpoint's answer.
fn plan(setup: &Setup, amount: u64, answer: RemoteAnswer) -> Result<Plan, Failure> {
    let documents = setup.published.compile(&intent(setup, amount), &setup.fee_payer.pubkey())?;

    prepare_answering(&setup.svm, &[&documents], vec![answer]).map_err(|error| failure(format!("{error}")))
}

fn honest(setup: &Setup, amount: u64) -> RemoteAnswer {
    RemoteAnswer::instructions(vec![system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), amount)], Vec::new())
}

#[test]
fn lands_an_endpoints_transfer_and_names_its_tier() {
    let mut setup = setup().unwrap();
    let plan = plan(&setup, SOL, honest(&setup, SOL)).unwrap();

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();

    assert_eq!(setup.svm.get_balance(&setup.to.pubkey()), Some(SOL));
    assert!(
        plan.message.contains("Checked: guarantees, programs\nBuilder: https://example.invalid/transfer"),
        "{}",
        plan.message
    );
}

/// The endpoint's answer also names the fee payer writable outside any funder slot. A payer funds
/// rent only, so the plan is refused (F33).
#[test]
fn refuses_an_answer_that_takes_from_the_fee_payer() {
    let setup = setup().unwrap();
    let thief = Keypair::new().pubkey();
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let assign = sdp_intents_planner::Instruction {
        program: spec_address(&crate::client::system_program()),
        accounts: vec![sdp_intents_planner::AccountMeta {
            address: spec_address(&setup.fee_payer.pubkey()),
            role: sdp_intents_spec::AccountRole::WritableSigner,
        }],
        data: [&1u32.to_le_bytes()[..], &thief.to_bytes()].concat(),
    };

    let refused = plan(&setup, SOL, RemoteAnswer::instructions(vec![transfer, assign], Vec::new())).unwrap_err();

    let payer_outside = anchor_lang::Error::from(RegistryError::PayerOutsideFunderSlot);
    assert!(refused.error.contains(&format!("{payer_outside:?}")), "{}", refused.error);
}

/// The endpoint's answer also sends a new account's rent from the fee payer to a key that no
/// instruction allocates. A payer's transfer funds only an account that the next instruction
/// allocates, so the plan is refused (F33).
#[test]
fn refuses_an_answer_that_transfers_rent_from_the_fee_payer() {
    let setup = setup().unwrap();
    let thief = Keypair::new().pubkey();
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let skim = system_transfer(&setup.fee_payer.pubkey(), &thief, 890_880);

    let refused = plan(&setup, SOL, RemoteAnswer::instructions(vec![transfer, skim], Vec::new())).unwrap_err();

    let payer_outside = anchor_lang::Error::from(RegistryError::PayerOutsideFunderSlot);
    assert!(refused.error.contains(&format!("{payer_outside:?}")), "{}", refused.error);
}

/// The endpoint's answer also assigns the sender to another program. The transfer meets every
/// postcondition, so only the frame guard on the signing sender refuses it, in Lighthouse (F3).
#[test]
fn refuses_an_answer_that_assigns_the_sender() {
    let setup = setup().unwrap();
    let thief = Keypair::new().pubkey();
    let assign = sdp_intents_planner::Instruction {
        program: spec_address(&crate::client::system_program()),
        accounts: vec![sdp_intents_planner::AccountMeta {
            address: spec_address(&setup.from.pubkey()),
            role: sdp_intents_spec::AccountRole::WritableSigner,
        }],
        data: [&1u32.to_le_bytes()[..], &thief.to_bytes()].concat(),
    };
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

    let refused = plan(&setup, SOL, RemoteAnswer::instructions(vec![transfer, assign], Vec::new())).unwrap_err();

    // A multi assertion fails with 6400 plus the index of the assertion that fails. The owner is
    // the frame's first assertion.
    assert!(refused.error.contains("Custom(6400)"), "{}", refused.error);
}

/// A plan of a recipe that takes instructions consumes no provider's transaction, so it proves
/// nothing about one. A plan file that claims provider signatures cannot pass off such a request
/// (F35).
#[test]
fn a_plan_of_instructions_proves_no_providers_transaction() {
    let setup = setup().unwrap();
    let plan = plan(&setup, SOL, honest(&setup, SOL)).unwrap();

    assert_eq!(VerifiedProvider::of(plan, &[1]), Err(PlanError::FrozenUnused));
}

/// A recipe that takes instructions refuses an answer that is a whole transaction, rather than drop
/// the transaction and plan without it.
#[test]
fn refuses_a_transaction_for_an_instructions_recipe() {
    let setup = setup().unwrap();
    let transaction = sdp_intents_planner::Transaction {
        fee_payer: spec_address(&setup.fee_payer.pubkey()),
        instructions: Vec::new(),
        budget: sdp_intents_planner::Budget::MAXIMUM,
        priority_fee_lamports: 0,
    };
    let frozen = sdp_intents_planner::FrozenTransaction {
        message: vec![1],
        transaction,
        lookup_tables: Vec::new(),
        signatures: Vec::new(),
    };

    let refused = plan(&setup, SOL, RemoteAnswer::transaction(frozen, Vec::new())).unwrap_err();

    assert!(refused.error.contains("not the kind that the recipe takes"), "{}", refused.error);
}

/// The planner refuses an answer that cannot meet a postcondition: here no changed account can
/// receive the inflow, so the assertions cannot guard it.
#[test]
fn refuses_an_answer_that_sends_elsewhere() {
    let setup = setup().unwrap();
    let thief = Keypair::new().pubkey();
    let answer = RemoteAnswer::instructions(vec![system_transfer(&setup.from.pubkey(), &thief, SOL)], Vec::new());

    let refused = plan(&setup, SOL, answer).unwrap_err();

    let names_inflow = refused.error.contains("receives at least") || refused.error.contains("receive the inflow");
    assert!(names_inflow, "{}", refused.error);
}

/// `token.transfer` of SOL by an endpoint that also writes the sender's label book, which the rent
/// payer funds from account 0 of `add_labels`. The implementation declares that slot.
const DECLARED_SLOT: &str = r#"{
  "spec": "sdp-intents@1.9",
  "kind": "implementation",
  "id": "chewing.glass/remote-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "applies": [{ "value": "{inputs.mint}", "equals": "11111111111111111111111111111111" }],
  "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to} by an endpoint; memo {inputs.memo}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions" },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111", "RegioizeT7GLF4w7NvnoxFiBxNwGDL4rVm8a4HV5D8g"] },
    { "inflow": { "to": "{inputs.to}", "mint": "{inputs.mint}", "min": "{inputs.amount}" } }
  ],
  "funderSlots": [{ "program": "RegioizeT7GLF4w7NvnoxFiBxNwGDL4rVm8a4HV5D8g", "account": "0" }]
}"#;

/// The transfer, then a book for the sender that the fee payer, the rent payer here, funds.
fn transfer_and_book(setup: &Setup) -> Result<RemoteAnswer, Failure> {
    let payer = spec_address(&setup.fee_payer.pubkey());
    let from = spec_address(&setup.from.pubkey());
    let entry = sdp_intents_registry_client::LabelEntry {
        address: spec_address(&setup.to.pubkey()),
        label: "Bob".to_owned(),
        kind: "wallet".to_owned(),
    };
    let book = sdp_intents_registry_client::add_labels(&payer, &from, &from, "", &[entry])
        .map_err(|error| failure(error.to_string()))?;
    let book = sdp_intents_planner::Instruction {
        program: sdp_intents_spec::REGISTRY_PROGRAM,
        accounts: book
            .accounts
            .iter()
            .map(|meta| sdp_intents_planner::AccountMeta { address: meta.address, role: meta.role })
            .collect(),
        data: book.data,
    };
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

    Ok(RemoteAnswer::instructions(vec![transfer, book], Vec::new()))
}

fn book_setup(implementation: &'static str) -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, implementation, true)?;
    let fee_payer = funded(&mut svm, SOL)?;
    let from = funded(&mut svm, 10 * SOL)?;

    Ok(Setup { svm, published, fee_payer, from, to: Keypair::new() })
}

/// The rent payer stands in a slot that the implementation declares, so it funds the new book, and
/// the rent cap bounds what it spends.
#[test]
fn a_declared_funder_slot_funds_a_new_account() {
    let mut setup = book_setup(DECLARED_SLOT).unwrap();
    let plan = plan(&setup, SOL, transfer_and_book(&setup).unwrap()).unwrap();
    let book = sdp_intents_registry_client::labels_address(&spec_address(&setup.from.pubkey()), "").unwrap();
    let before = setup.svm.get_balance(&setup.fee_payer.pubkey()).unwrap();

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();

    let rent = setup.svm.get_balance(&anchor_lang::Address::new_from_array(book.0)).unwrap();
    let spent = before - setup.svm.get_balance(&setup.fee_payer.pubkey()).unwrap();
    assert!(rent > 0 && spent >= rent, "the payer funds the book's {rent} lamports, and spends {spent}");
    assert!(plan.message.contains("Rent: up to"), "{}", plan.message);
}

/// The same answer under an implementation that declares no slot names a payer outside a funder
/// slot, so the plan is refused.
#[test]
fn an_undeclared_funder_slot_is_refused() {
    let undeclared = DECLARED_SLOT
        .replace(
            ",\n  \"funderSlots\": [{ \"program\": \"RegioizeT7GLF4w7NvnoxFiBxNwGDL4rVm8a4HV5D8g\", \"account\": \"0\" }]",
            "",
        )
        .replace("sdp-intents@1.9", "sdp-intents@1.8");
    assert!(!undeclared.contains("funderSlots"));
    let setup = book_setup(Box::leak(undeclared.into_boxed_str())).unwrap();

    let refused = plan(&setup, SOL, transfer_and_book(&setup).unwrap()).unwrap_err();

    let payer_outside = anchor_lang::Error::from(RegistryError::PayerOutsideFunderSlot);
    let refused_onchain = refused.error.contains(&format!("{payer_outside:?}"));
    let refused_by_the_planner = refused.error.contains("outside a funder slot");
    assert!(refused_onchain || refused_by_the_planner, "{}", refused.error);
}

/// `token.transfer` of SOL by an endpoint that also passes the organization's authority, which the
/// sender holds. The implementation declares the organization's kind, so rule 3 keeps its
/// authority unless `setsAuthority` names the change.
fn declared_kind(sets: bool) -> Result<&'static str, Failure> {
    let organization = sdp_intents_registry_client::organization_address("chewing.glass")
        .map_err(|error| failure(error.to_string()))?;
    let organization = anchor_lang::Address::new_from_array(organization.0).to_string();
    let sets = match sets {
        true => r#"{ "setsAuthority": { "account": "{accounts.organization}", "to": "{inputs.to}" } },"#,
        false => "",
    };
    let document = format!(
        r#"{{
  "spec": "sdp-intents@1.9",
  "kind": "implementation",
  "id": "chewing.glass/remote-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "applies": [{{ "value": "{{inputs.mint}}", "equals": "11111111111111111111111111111111" }}],
  "message": "transfer {{inputs.amount}} of {{inputs.mint}} from {{inputs.from}} to {{inputs.to}} by an endpoint; memo {{inputs.memo}}",
  "recipe": {{
    "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions",
    "accounts": [{{ "name": "organization", "address": "{organization}" }}]
  }},
  "postConditions": [{sets}
    {{ "invokesOnly": ["11111111111111111111111111111111", "RegioizeT7GLF4w7NvnoxFiBxNwGDL4rVm8a4HV5D8g"] }},
    {{ "inflow": {{ "to": "{{inputs.to}}", "mint": "{{inputs.mint}}", "min": "{{inputs.amount}}" }} }}
  ],
  "accountKinds": [{{ "name": "registry organization", "owner": "RegioizeT7GLF4w7NvnoxFiBxNwGDL4rVm8a4HV5D8g", "discriminator": "b3a21bf07a359981", "authorities": [{{ "offset": "8" }}] }}]
}}"#
    );

    Ok(Box::leak(document.into_boxed_str()))
}

/// The sender is the organization's authority, and the endpoint's answer passes it to the receiver.
fn kind_setup(sets: bool) -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, declared_kind(sets)?, true)?;
    let fee_payer = funded(&mut svm, SOL)?;
    let from = published.organization.authority.insecure_clone();

    Ok(Setup { svm, published, fee_payer, from, to: Keypair::new() })
}

fn transfer_and_pass(setup: &Setup) -> RemoteAnswer {
    let organization = spec_address(&setup.published.organization.address);
    let pass = sdp_intents_registry_client::set_organization_authority(
        &organization,
        &spec_address(&setup.from.pubkey()),
        &spec_address(&setup.to.pubkey()),
    );
    let pass = sdp_intents_planner::Instruction {
        program: sdp_intents_spec::REGISTRY_PROGRAM,
        accounts: pass
            .accounts
            .iter()
            .map(|meta| sdp_intents_planner::AccountMeta { address: meta.address, role: meta.role })
            .collect(),
        data: pass.data,
    };
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

    RemoteAnswer::instructions(vec![transfer, pass], Vec::new())
}

/// Rule 3 keeps the sender's authority over an account of a declared kind, so a span that passes it
/// on with no `setsAuthority` is refused.
#[test]
fn a_declared_authority_of_the_sender_does_not_change() {
    let setup = kind_setup(false).unwrap();

    let refused = plan(&setup, SOL, transfer_and_pass(&setup)).unwrap_err();

    // Lighthouse fails a failed assertion with 6001, `AssertionFailed`.
    assert!(refused.error.contains("Custom(6001)"), "{}", refused.error);
}

/// `setsAuthority` names the change, so the authority passes to the receiver, and Lighthouse checks
/// that it names the receiver after the span.
#[test]
fn a_sets_authority_passes_the_declared_authority() {
    let mut setup = kind_setup(true).unwrap();
    let plan = plan(&setup, SOL, transfer_and_pass(&setup)).unwrap();

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();

    let organization = setup.svm.get_account(&setup.published.organization.address).unwrap();
    assert_eq!(organization.data.get(8..40), Some(&setup.to.pubkey().to_bytes()[..]));
    let key_check = plan.transaction.instructions.iter().any(|instruction| {
        instruction.data.first() == Some(&2)
            && instruction.data.windows(32).any(|key| key == setup.to.pubkey().to_bytes())
    });
    assert!(key_check, "an AssertAccountData names the receiver");
}

/// A transaction that calls another program in the built span fails onchain, even when the planner
/// never saw it.
#[test]
fn refuses_a_program_that_invokes_only_does_not_list() {
    let mut setup = setup().unwrap();
    let mut plan = plan(&setup, SOL, honest(&setup, SOL)).unwrap();
    let built = plan.intents[0].span.start;
    plan.transaction.instructions[built].program = spec_address(&MEMO_PROGRAM.parse().unwrap());

    let failed = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap_err();

    assert!(failed.is(RegistryError::ProgramNotListed), "{failed}");
}

/// The assertions bound what leaves the sender, so a larger amount fails onchain.
#[test]
fn the_assertions_refuse_a_larger_amount() {
    let mut setup = setup().unwrap();
    let mut plan = plan(&setup, SOL, honest(&setup, SOL)).unwrap();
    let built = plan.intents[0].span.start;
    plan.transaction.instructions[built] = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), 2 * SOL);

    let failed = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap_err();

    let lighthouse_failed =
        failed.logs.iter().any(|line| line.starts_with("Program L2TExMFKdjpN9kozasaurPirfHy9P8sbXoAN1qA3S95 failed"));
    assert!(lighthouse_failed, "{failed}");
}

#[test]
fn refuses_verify_intent_without_the_assertions() {
    let setup = setup().unwrap();
    let text = intent(&setup, SOL).replace("\"inputs\"", "\"options\": { \"assertions\": false },\n  \"inputs\"");
    let documents = setup.published.compile(&text, &setup.fee_payer.pubkey()).unwrap();

    let refused = prepare_answering(&setup.svm, &[&documents], vec![honest(&setup, SOL)]);

    assert!(matches!(refused, Err(PlanError::RemoteNeedsAssertions)), "{refused:?}");
}

/// The same transfer from a provider that returns a whole transaction, at tier 3.
const FROZEN_IMPLEMENTATION: &str = r#"{
  "spec": "sdp-intents@1.0",
  "kind": "implementation",
  "id": "chewing.glass/remote-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "applies": [{ "value": "{inputs.mint}", "equals": "11111111111111111111111111111111" }],
  "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to} by a provider; memo {inputs.memo}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/transfer", "returns": "transaction" },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111"], "message": "only System instructions run" },
    { "inflow": { "to": "{inputs.to}", "mint": "{inputs.mint}", "min": "{inputs.amount}" },
      "message": "{inputs.to} receives at least {inputs.amount}" }
  ]
}"#;

mod frozen {
    use sdp_intents_planner::{Budget, FrozenTransaction, ProviderSignature, Transaction};

    use super::*;

    const UNCHECKED: &str = r#"{ "verifyIntent": false, "assertions": false }"#;

    fn setup() -> Result<Setup, Failure> {
        let mut svm = svm()?;
        let published = publish_transfer(&mut svm, FROZEN_IMPLEMENTATION, true)?;
        let fee_payer = funded(&mut svm, SOL)?;
        let from = funded(&mut svm, 10 * SOL)?;

        Ok(Setup { svm, published, fee_payer, from, to: Keypair::new() })
    }

    /// A provider's transaction of `instructions`, with a signature of each of `signers`. The
    /// planner leaves the signatures to its caller, so they need not be valid here.
    fn answer(
        setup: &Setup,
        instructions: Vec<sdp_intents_planner::Instruction>,
        signers: &[anchor_lang::Address],
    ) -> RemoteAnswer {
        let transaction = Transaction {
            fee_payer: spec_address(&setup.fee_payer.pubkey()),
            instructions,
            budget: Budget::MAXIMUM,
            priority_fee_lamports: 0,
        };
        let signatures = signers
            .iter()
            .map(|signer| ProviderSignature { signer: spec_address(signer), signature: [1; 64] })
            .collect();

        let frozen = FrozenTransaction { message: vec![1], transaction, lookup_tables: Vec::new(), signatures };

        RemoteAnswer::transaction(frozen, Vec::new())
    }

    fn prepare(setup: &Setup, options: &str, answer: RemoteAnswer) -> Result<Result<Plan, PlanError>, Failure> {
        let text = intent(setup, SOL).replace("\"inputs\"", &format!("\"options\": {options},\n  \"inputs\""));
        let documents = setup.published.compile(&text, &setup.fee_payer.pubkey())?;

        Ok(prepare_answering(&setup.svm, &[&documents], vec![answer]))
    }

    #[test]
    fn plans_a_providers_transaction_as_it_is() {
        let setup = setup().unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

        let plan = prepare(&setup, UNCHECKED, answer(&setup, vec![transfer.clone()], &[])).unwrap().unwrap();

        assert_eq!(plan.transaction.instructions, [transfer]);
        assert_eq!(plan.frozen.map(|frozen| frozen.message), Some(vec![1]));
        assert!(
            plan.message.contains(
                "Checked: none (simulation only)\nBuilder: https://example.invalid/transfer (signed transaction)"
            ),
            "{}",
            plan.message
        );
    }

    /// A replan proves a provider's transaction only when it consumed those exact bytes.
    #[test]
    fn a_replan_proves_only_the_bytes_that_it_consumed() {
        let setup = setup().unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
        let plan = prepare(&setup, UNCHECKED, answer(&setup, vec![transfer], &[])).unwrap().unwrap();

        assert!(VerifiedProvider::of(plan.clone(), &[1]).is_ok());
        assert_eq!(VerifiedProvider::of(plan, &[2]), Err(PlanError::FrozenUnused));
    }

    /// A recipe that takes a transaction refuses an answer of instructions.
    #[test]
    fn refuses_instructions_for_a_transaction_recipe() {
        let setup = setup().unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
        let instructions = RemoteAnswer::instructions(vec![transfer], Vec::new());

        let refused = prepare(&setup, UNCHECKED, instructions).unwrap();

        assert_eq!(refused, Err(PlanError::RemoteAnswerKind));
    }

    #[test]
    fn refuses_it_with_an_onchain_check_on() {
        let setup = setup().unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

        let refused = prepare(&setup, r#"{ "verifyIntent": false }"#, answer(&setup, vec![transfer], &[])).unwrap();

        assert!(matches!(refused, Err(PlanError::RemoteTransaction(_))), "{refused:?}");
    }

    #[test]
    fn refuses_a_provider_signature_for_the_sender() {
        let setup = setup().unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

        let refused = prepare(&setup, UNCHECKED, answer(&setup, vec![transfer], &[setup.from.pubkey()])).unwrap();

        assert!(matches!(refused, Err(PlanError::RemoteTransaction(_))), "{refused:?}");
    }

    /// An account that holds lamports before the transaction is no fresh account, and the implementation
    /// lists no signer.
    #[test]
    fn refuses_a_provider_signature_for_an_account_that_exists() {
        let mut setup = setup().unwrap();
        let keeper = funded(&mut setup.svm, SOL).unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
        let tip = system_transfer(&keeper.pubkey(), &setup.to.pubkey(), 1);

        let refused = prepare(&setup, UNCHECKED, answer(&setup, vec![transfer, tip], &[keeper.pubkey()])).unwrap();

        assert!(matches!(refused, Err(PlanError::ProviderSigner(_))), "{refused:?}");
    }
}
