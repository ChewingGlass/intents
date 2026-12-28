//! `execute` for a remote recipe. Nothing rebuilds the endpoint's instructions, so the tests
//! show what still holds: each program is one that `invokesOnly` lists, each role is what the plan
//! states, and the assertions bound what leaves the sender.

use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{Plan, PlanError, RemoteAnswer, VerifiedProvider};
use intents_program_testing::prepare_answering;
use registry::RegistryError;

use crate::intents::{publish_transfer, spec_address, system_transfer, Published};
use crate::svm::{failure, funded, send_plan, svm, Failure, SOL};

/// `token.transfer` of SOL by an endpoint. The implementation adds the recipient's inflow, because the
/// interface does not promise it, and only the postconditions hold for a remote recipe.
pub(crate) const IMPLEMENTATION: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/remote-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "applies": [{ "value": "{inputs.mint}", "equals": "11111111111111111111111111111111" }],
  "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to} by an endpoint; memo {inputs.memo}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/transfer", "returns": "instructions" },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111"] },
    { "inflow": { "to": "{inputs.to}", "mint": "{inputs.mint}", "min": "{inputs.amount}" } }
  ]
}"#;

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
  "spec": "intents@1",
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
    let assign = intents_planner::Instruction {
        program: spec_address(&crate::client::system_program()),
        accounts: vec![intents_planner::AccountMeta {
            address: spec_address(&setup.fee_payer.pubkey()),
            role: intents_spec::AccountRole::WritableSigner,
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
/// postcondition, so only the frame guard on the signing sender refuses it, in `execute` (F3).
#[test]
fn refuses_an_answer_that_assigns_the_sender() {
    let setup = setup().unwrap();
    let thief = Keypair::new().pubkey();
    let assign = intents_planner::Instruction {
        program: spec_address(&crate::client::system_program()),
        accounts: vec![intents_planner::AccountMeta {
            address: spec_address(&setup.from.pubkey()),
            role: intents_spec::AccountRole::WritableSigner,
        }],
        data: [&1u32.to_le_bytes()[..], &thief.to_bytes()].concat(),
    };
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

    let refused = plan(&setup, SOL, RemoteAnswer::instructions(vec![transfer, assign], Vec::new())).unwrap_err();

    let failed = anchor_lang::Error::from(RegistryError::PostconditionFailed);
    assert!(refused.error.contains(&format!("{failed:?}")), "{}", refused.error);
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
    let transaction = intents_planner::Transaction {
        fee_payer: spec_address(&setup.fee_payer.pubkey()),
        instructions: Vec::new(),
        budget: intents_planner::Budget::MAXIMUM,
        priority_fee_lamports: 0,
    };
    let frozen = intents_planner::FrozenTransaction {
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

/// The same transfer from a provider that returns a whole transaction, at tier 3.
pub(crate) const FROZEN_IMPLEMENTATION: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/remote-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "applies": [{ "value": "{inputs.mint}", "equals": "11111111111111111111111111111111" }],
  "message": "transfer {inputs.amount} of {inputs.mint} from {inputs.from} to {inputs.to} by a provider; memo {inputs.memo}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/transfer", "returns": "transaction" },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111"] },
    { "inflow": { "to": "{inputs.to}", "mint": "{inputs.mint}", "min": "{inputs.amount}" } }
  ]
}"#;

mod frozen {
    use intents_planner::{Budget, Delivery, FrozenTransaction, ProviderSignature, Transaction};
    use intents_program_testing::Documents;

    use super::*;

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
        instructions: Vec<intents_planner::Instruction>,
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

    fn prepare(setup: &Setup, delivery: Delivery, answer: RemoteAnswer) -> Result<Result<Plan, PlanError>, Failure> {
        let documents = setup.published.compile(&intent(setup, SOL), &setup.fee_payer.pubkey())?;
        let documents = Documents { delivery, ..documents };

        Ok(prepare_answering(&setup.svm, &[&documents], vec![answer]))
    }

    #[test]
    fn plans_a_providers_transaction_as_it_is() {
        let setup = setup().unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

        let plan = prepare(&setup, Delivery::BuiltOnly, answer(&setup, vec![transfer.clone()], &[])).unwrap().unwrap();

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
        let plan = prepare(&setup, Delivery::BuiltOnly, answer(&setup, vec![transfer], &[])).unwrap().unwrap();

        assert!(VerifiedProvider::of(plan.clone(), &[1]).is_ok());
        assert_eq!(VerifiedProvider::of(plan, &[2]), Err(PlanError::FrozenUnused));
    }

    /// A recipe that takes a transaction refuses an answer of instructions.
    #[test]
    fn refuses_instructions_for_a_transaction_recipe() {
        let setup = setup().unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
        let instructions = RemoteAnswer::instructions(vec![transfer], Vec::new());

        let refused = prepare(&setup, Delivery::BuiltOnly, instructions).unwrap();

        assert_eq!(refused, Err(PlanError::RemoteAnswerKind));
    }

    #[test]
    fn refuses_it_with_an_onchain_check_on() {
        let setup = setup().unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

        let refused = prepare(&setup, Delivery::Registry, answer(&setup, vec![transfer], &[])).unwrap();

        assert!(matches!(refused, Err(PlanError::RemoteTransaction(_))), "{refused:?}");
    }

    #[test]
    fn refuses_a_provider_signature_for_the_sender() {
        let setup = setup().unwrap();
        let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);

        let refused =
            prepare(&setup, Delivery::BuiltOnly, answer(&setup, vec![transfer], &[setup.from.pubkey()])).unwrap();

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

        let refused =
            prepare(&setup, Delivery::BuiltOnly, answer(&setup, vec![transfer, tip], &[keeper.pubkey()])).unwrap();

        assert!(matches!(refused, Err(PlanError::ProviderSigner(_))), "{refused:?}");
    }
}

/// The memo program, which no remote recipe of these tests lists unless the test adds it.
const MEMO_PROGRAM: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";
const MEMO: anchor_lang::Address = anchor_lang::Address::from_str_const(MEMO_PROGRAM);

/// [`IMPLEMENTATION`] that also lists the memo program, with `funder_slots` as its funder slots.
fn listing_memo(funder_slots: &str) -> &'static str {
    let listed = IMPLEMENTATION.replace(
        r#""invokesOnly": ["11111111111111111111111111111111"]"#,
        &format!(r#""invokesOnly": ["11111111111111111111111111111111", "{MEMO_PROGRAM}"]"#),
    );
    let with_slots = listed.replacen("\n}", &format!(",\n  \"funderSlots\": {funder_slots}\n}}"), 1);

    Box::leak(with_slots.into_boxed_str())
}

/// The honest transfer, then a memo that `signer` signs.
fn transfer_and_memo(
    setup: &crate::execute::Transfer,
    signer: &anchor_lang::Address,
) -> Vec<intents_planner::Instruction> {
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let memo = intents_planner::Instruction {
        program: spec_address(&MEMO),
        accounts: vec![intents_planner::AccountMeta {
            address: spec_address(signer),
            role: intents_spec::AccountRole::ReadonlySigner,
        }],
        data: b"rent".to_vec(),
    };

    vec![transfer, memo]
}

/// The sender pays the fee, and the span names it only readonly, so no guard holds it. A call runs
/// with the roles of its build, so the runtime refuses a debit, an assign and an allocate of it.
#[test]
fn a_call_cannot_change_a_fee_payer_that_it_names_readonly() {
    const ASSIGN: u32 = 1;
    const TRANSFER: u32 = 2;
    const ALLOCATE: u32 = 8;
    let changes = [
        ([&TRANSFER.to_le_bytes()[..], &SOL.to_le_bytes()].concat(), "ReadonlyLamportChange"),
        ([&ASSIGN.to_le_bytes()[..], MEMO.as_ref()].concat(), "ModifiedProgramId"),
        ([&ALLOCATE.to_le_bytes()[..], &8u64.to_le_bytes()].concat(), "ReadonlyDataModified"),
    ];

    for (data, refusal) in changes {
        let mut setup = crate::execute::Transfer::new(IMPLEMENTATION).unwrap();
        setup.fee_payer = setup.from.insecure_clone();
        let meta = |address: anchor_lang::Address, role| intents_planner::AccountMeta {
            address: spec_address(&address),
            role,
        };
        let call = intents_planner::Instruction {
            program: spec_address(&crate::client::system_program()),
            accounts: vec![
                meta(setup.from.pubkey(), intents_spec::AccountRole::ReadonlySigner),
                meta(setup.to.pubkey(), intents_spec::AccountRole::Writable),
            ],
            data,
        };
        let text = setup.intent("remote-transfer", &crate::client::system_program(), SOL);
        let bundle = setup.bundle(&[setup.supplied_step(&text, vec![call], true).unwrap()]).unwrap();

        let failed = send_plan(&mut setup.svm, &bundle, &[&setup.from]).unwrap_err();

        assert!(failed.error.contains(refusal), "{failed}");
    }
}

/// The payer stands in a slot that the implementation declares, so `execute` runs the span.
#[test]
fn a_declared_funder_slot_admits_the_payer() {
    let slots = format!(r#"[{{ "program": "{MEMO_PROGRAM}", "account": "0" }}]"#);
    let mut setup = crate::execute::Transfer::new(listing_memo(&slots)).unwrap();
    let text = setup.intent("remote-transfer", &crate::client::system_program(), SOL);
    let instructions = transfer_and_memo(&setup, &setup.fee_payer.pubkey());
    let bundle = setup.bundle(&[setup.supplied_step(&text, instructions, true).unwrap()]).unwrap();

    setup.send(&bundle).unwrap();

    assert_eq!(setup.svm.get_balance(&setup.to.pubkey()), Some(SOL));
}

/// The same span under an implementation that declares no slot names the payer outside a funder
/// slot, so `execute` refuses it.
#[test]
fn an_undeclared_funder_slot_is_refused() {
    let mut setup = crate::execute::Transfer::new(listing_memo("[]")).unwrap();
    let text = setup.intent("remote-transfer", &crate::client::system_program(), SOL);
    let instructions = transfer_and_memo(&setup, &setup.fee_payer.pubkey());
    let bundle = setup.bundle(&[setup.supplied_step(&text, instructions, true).unwrap()]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::PayerOutsideFunderSlot), "{failed}");
    assert_eq!(setup.svm.get_balance(&setup.to.pubkey()), None);
}

/// The honest transfer, then a debit of a token account of `payer` that `payer` signs.
fn transfer_and_payer_debit(
    setup: &mut crate::execute::Transfer,
    payer: &anchor_lang::Address,
) -> Result<Vec<intents_planner::Instruction>, Failure> {
    let mint = Keypair::new().pubkey();
    let (source, destination) = (Keypair::new().pubkey(), Keypair::new().pubkey());
    crate::token::set_mint(&mut setup.svm, &mint, 6)?;
    crate::token::set_token_account(&mut setup.svm, &source, &mint, payer, 1_000)?;
    crate::token::set_token_account(&mut setup.svm, &destination, &mint, &Keypair::new().pubkey(), 0)?;

    let meta =
        |address: &anchor_lang::Address, role| intents_planner::AccountMeta { address: spec_address(address), role };
    let debit = intents_planner::Instruction {
        program: spec_address(&crate::token::TOKEN_PROGRAM),
        accounts: vec![
            meta(&source, intents_spec::AccountRole::Writable),
            meta(&destination, intents_spec::AccountRole::Writable),
            meta(payer, intents_spec::AccountRole::WritableSigner),
        ],
        data: [&[3][..], &1_000u64.to_le_bytes()].concat(),
    };

    Ok(vec![system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL), debit])
}

/// [`IMPLEMENTATION`] that also lists the token program, with `funder_slots` as its funder slots.
fn listing_token(funder_slots: &str) -> &'static str {
    let token_program = crate::token::TOKEN_PROGRAM;
    let listed = IMPLEMENTATION.replace(
        r#""invokesOnly": ["11111111111111111111111111111111"]"#,
        &format!(r#""invokesOnly": ["11111111111111111111111111111111", "{token_program}"]"#),
    );
    let with_slots = listed.replacen("\n}", &format!(",\n  \"funderSlots\": {funder_slots}\n}}"), 1);

    Box::leak(with_slots.into_boxed_str())
}

/// The payer is no signer input, so the guards keep its tokens, also in a slot that the
/// implementation declares.
#[test]
fn a_payer_loses_no_token_in_a_declared_slot() {
    let token_program = crate::token::TOKEN_PROGRAM;
    let slots = format!(r#"[{{ "program": "{token_program}", "dataPrefix": "03", "account": "2" }}]"#);
    let mut setup = crate::execute::Transfer::new(listing_token(&slots)).unwrap();
    let text = setup.intent("remote-transfer", &crate::client::system_program(), SOL);
    let fee_payer = setup.fee_payer.pubkey();
    let instructions = transfer_and_payer_debit(&mut setup, &fee_payer).unwrap();
    let bundle = setup.bundle(&[setup.supplied_step(&text, instructions, true).unwrap()]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::PostconditionFailed), "{failed}");
    assert_eq!(setup.svm.get_balance(&setup.to.pubkey()), None);
}

/// A supplied instruction of a program that `invokesOnly` does not list fails, even when the planner
/// never saw it.
#[test]
fn refuses_a_program_that_invokes_only_does_not_list() {
    let mut setup = crate::execute::Transfer::new(IMPLEMENTATION).unwrap();
    let text = setup.intent("remote-transfer", &crate::client::system_program(), SOL);
    let instructions = transfer_and_memo(&setup, &setup.from.pubkey());
    let bundle = setup.bundle(&[setup.supplied_step(&text, instructions, true).unwrap()]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::ProgramNotListed), "{failed}");
}

/// The upgradeable loader, whose program data names the upgrade authority at byte 13.
const LOADER: &str = "BPFLoaderUpgradeab1e11111111111111111111111";

/// Rule 3 keeps the sender's authority over a program's data, a native kind, so a span that passes
/// it to the receiver fails. The sender is the test builder's upgrade authority.
#[test]
fn the_senders_upgrade_authority_does_not_change() {
    let listing_loader = IMPLEMENTATION.replace(
        r#""invokesOnly": ["11111111111111111111111111111111"]"#,
        &format!(r#""invokesOnly": ["11111111111111111111111111111111", "{LOADER}"]"#),
    );
    let mut setup = crate::execute::Transfer::new(Box::leak(listing_loader.into_boxed_str())).unwrap();
    let loader: anchor_lang::Address = LOADER.parse().unwrap();
    let program_data = anchor_lang::Address::find_program_address(&[test_builder::ID.as_ref()], &loader).0;
    let mut account = setup.svm.get_account(&program_data).unwrap();
    account.data[12] = 1;
    account.data[13..45].copy_from_slice(setup.from.pubkey().as_ref());
    setup.svm.set_account(program_data, account).unwrap();

    const SET_AUTHORITY: u32 = 4;
    let meta =
        |address: &anchor_lang::Address, role| intents_planner::AccountMeta { address: spec_address(address), role };
    let pass = intents_planner::Instruction {
        program: spec_address(&loader),
        accounts: vec![
            meta(&program_data, intents_spec::AccountRole::Writable),
            meta(&setup.from.pubkey(), intents_spec::AccountRole::ReadonlySigner),
            meta(&setup.to.pubkey(), intents_spec::AccountRole::Readonly),
        ],
        data: SET_AUTHORITY.to_le_bytes().to_vec(),
    };
    let text = setup.intent("remote-transfer", &crate::client::system_program(), SOL);
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let bundle = setup.bundle(&[setup.supplied_step(&text, vec![transfer, pass], true).unwrap()]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::PostconditionFailed), "{failed}");
    let data = setup.svm.get_account(&program_data).unwrap().data;
    assert_eq!(data.get(13..45), Some(setup.from.pubkey().as_ref()));
}

/// A static transfer that also passes the organization to the receiver. `kinds` is the
/// `accountKinds` member, or nothing.
fn passing_transfer(kinds: &str) -> Result<&'static str, Failure> {
    use anchor_lang::Discriminator;

    let organization =
        intents_registry_client::organization_address("chewing.glass").map_err(|error| failure(error.to_string()))?;
    let organization = anchor_lang::Address::new_from_array(organization.0);
    let set_authority: String = registry::instruction::SetOrganizationAuthority::DISCRIMINATOR
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let registry = registry::ID;
    let document = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/passing-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "applies": [{{ "value": "{{inputs.mint}}", "equals": "11111111111111111111111111111111" }}, {{ "value": "{{inputs.memo}}", "present": false }}],
  "message": "transfer {{inputs.amount}} SOL from {{inputs.from}} to {{inputs.to}}, and pass the organization to {{inputs.to}}",
  "recipe": {{
    "kind": "static",
    "accounts": [
      {{ "name": "from", "address": "{{inputs.from}}", "writable": true, "signer": true }},
      {{ "name": "to", "address": "{{inputs.to}}", "writable": true }},
      {{ "name": "organization", "address": "{organization}", "writable": true }}
    ],
    "instructions": [
      {{
        "program": "11111111111111111111111111111111",
        "accounts": ["from", "to"],
        "data": [{{ "value": "02000000", "encoding": "hex" }}, {{ "value": "{{inputs.amount}}", "encoding": "u64le" }}]
      }},
      {{
        "program": "{registry}",
        "accounts": ["organization", "from"],
        "data": [{{ "value": "{set_authority}", "encoding": "hex" }}, {{ "value": "{{inputs.to}}", "encoding": "address" }}]
      }}
    ]
  }}{kinds}
}}"#
    );

    Ok(Box::leak(document.into_boxed_str()))
}

/// Rule 3 keeps the sender's authority over an account of a kind that the implementation declares,
/// so a span that passes it on fails. Without the declaration the registry organization is no kind
/// that the guards know, and the same span lands. The planner refuses the declared case first, so
/// the test builds the step by hand.
#[test]
fn a_declared_authority_of_the_sender_does_not_change() {
    let organization = |setup: &crate::execute::Transfer| {
        let address = setup.published.organization.address;
        setup.svm.get_account(&address).unwrap().data[8..40].to_vec()
    };
    let declared = r#",
  "accountKinds": [{ "name": "registry organization", "owner": "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky", "discriminator": "b3a21bf07a359981", "authorities": [{ "offset": "8" }] }]"#;

    for (kinds, refused) in [("", false), (declared, true)] {
        let mut setup = crate::execute::Transfer::new(passing_transfer(kinds).unwrap()).unwrap();
        setup.from = setup.published.organization.authority.insecure_clone();
        setup.svm.airdrop(&setup.from.pubkey(), 10 * SOL).unwrap();
        let text = setup.intent("passing-transfer", &crate::client::system_program(), SOL);
        let pass = intents_registry_client::set_organization_authority(
            &spec_address(&setup.published.organization.address),
            &spec_address(&setup.from.pubkey()),
            &spec_address(&setup.to.pubkey()),
        );
        let pass = intents_planner::Instruction {
            program: intents_spec::REGISTRY_PROGRAM,
            accounts: pass
                .accounts
                .iter()
                .map(|meta| intents_planner::AccountMeta { address: meta.address, role: meta.role })
                .collect(),
            data: pass.data,
        };
        let built = vec![system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL), pass];
        let bundle = setup.bundle(&[setup.supplied_step(&text, built, false).unwrap()]).unwrap();

        let sent = setup.send(&bundle);

        match refused {
            true => assert!(sent.is_err_and(|failed| failed.is(RegistryError::PostconditionFailed))),
            false => sent.unwrap(),
        }
        let kept = if refused { setup.from.pubkey() } else { setup.to.pubkey() };
        assert_eq!(organization(&setup), kept.as_ref().to_vec());
    }
}
