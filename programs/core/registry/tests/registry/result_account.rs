//! The result account: in `execute`, the Squads builder writes its proposal into the PDA
//! `["result", rent payer]` that the registry tops up, and the registry reads it from there. The
//! planner lists the account writable and counts the top-up in the step's rent cap.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::Signer;
use intents_planner::Plan;
use intents_spec::builder::{Built, RESULT_ACCOUNT_LEN, RESULT_SEED};
use intents_spec::invocation::execute_args::{ExecuteArgsView, StepView};
use intents_squads::{INITIATE, VOTE};
use registry::RegistryError;

use crate::client::system_program;
use crate::intents::with_steps;
use crate::squads::token2022::{token2022_setup, Extensions, Token2022, TokenSend};
use crate::squads::{keypair_setup, proposal_status, propose_plan, ProposalOptions, Setup, ACTIVE, NEXT_INDEX};
use crate::svm::{failure, lamports, send_plan, Failure};

const MAX_RETURN_DATA: usize = 1_024;

fn result_address(rent_payer: &Address) -> Address {
    Address::find_program_address(&[RESULT_SEED, rent_payer.as_ref()], &squads_builder::ID).0
}

/// The rent cap of the plan's one step.
fn planned_rent_cap(plan: &Plan) -> Result<u64, Failure> {
    let execute = plan.intents.first().and_then(|intent| intent.verify);
    let execute =
        execute.and_then(|at| plan.transaction.instructions.get(at)).ok_or_else(|| failure("no execute".into()))?;
    let data = execute.data.strip_prefix(&intents_spec::EXECUTE[..]).ok_or_else(|| failure("not execute".into()))?;
    let args = ExecuteArgsView::parse(data).map_err(|error| failure(format!("{error:?}")))?;

    args.steps.first().map(|step| step.rent_cap).ok_or_else(|| failure("no step".into()))
}

/// The length of the `BuiltV1` at the start of `data`: the one prefix that parses whole.
fn built_len(data: &[u8]) -> Option<usize> {
    (1..=data.len()).find(|len| data.get(..*len).is_some_and(|prefix| Built::parse(prefix).is_ok()))
}

/// The data of the rent payer's result account, once the Squads builder owns it.
fn result_data(svm: &LiteSVM, rent_payer: &Address) -> Option<Vec<u8>> {
    let account = svm.get_account(&result_address(rent_payer))?;

    (account.owner == squads_builder::ID).then_some(account.data)
}

fn result_rent(svm: &LiteSVM) -> u64 {
    svm.minimum_balance_for_rent_exemption(RESULT_ACCOUNT_LEN)
}

/// The member's send of a Token-2022 mint with a transfer hook, proposed at `index` through
/// `execute`. Its build is larger than return data.
fn hooked_send(token: &Token2022, index: u64) -> Result<Plan, Failure> {
    let options = ProposalOptions::at(index);

    let send = TokenSend::token_2022(token.mint).with_memo("a memo that makes the stored execute longer");

    send.propose(&token.setup, &token.member.pubkey(), options)
}

/// The keypair member's proposal of a SOL transfer through `execute`, with `rent_cap` in its step.
fn transfer_proposal(setup: &Setup, member: &Address, rent_cap: u64) -> Result<Plan, Failure> {
    with_steps(&propose_plan(setup, member)?, |step| StepView { rent_cap, ..step })
}

/// The registry funds only the shortfall of the result account, so lamports that it already holds
/// stay.
#[test]
fn a_squads_proposal_larger_than_return_data_builds_into_the_result_account() {
    let mut token = token2022_setup(Extensions::Hook).unwrap();
    let member = token.member.pubkey();
    let prefunded = solana_account::Account { lamports: 1_000, owner: system_program(), ..Default::default() };
    token.setup.svm.set_account(result_address(&member), prefunded).unwrap();
    let plan = hooked_send(&token, NEXT_INDEX).unwrap();

    send_plan(&mut token.setup.svm, &plan, &[&token.member]).unwrap();

    let data = result_data(&token.setup.svm, &member).unwrap();
    let len = built_len(&data).unwrap();
    assert!(len > MAX_RETURN_DATA, "{len} bytes");
    assert_eq!(data.len(), RESULT_ACCOUNT_LEN);
    assert_eq!(lamports(&token.setup.svm, &result_address(&member)), result_rent(&token.setup.svm));
    assert_eq!(proposal_status(&token.setup, NEXT_INDEX), Some(ACTIVE));
}

#[test]
fn the_result_account_is_reused_by_the_next_build() {
    let mut token = token2022_setup(Extensions::Hook).unwrap();
    let member = token.member.pubkey();
    let first = hooked_send(&token, NEXT_INDEX).unwrap();
    send_plan(&mut token.setup.svm, &first, &[&token.member]).unwrap();
    let first_build = result_data(&token.setup.svm, &member).unwrap();

    let next = NEXT_INDEX + 1;
    let second = hooked_send(&token, next).unwrap();
    send_plan(&mut token.setup.svm, &second, &[&token.member]).unwrap();

    let second_build = result_data(&token.setup.svm, &member).unwrap();
    assert_ne!(second_build, first_build);
    assert_eq!(second_build.len(), RESULT_ACCOUNT_LEN);
    assert_eq!(lamports(&token.setup.svm, &result_address(&member)), result_rent(&token.setup.svm));
    assert_eq!(proposal_status(&token.setup, next), Some(ACTIVE));
}

/// The builder writes only into an account that it owns. The registry then finds no result in the
/// account.
#[test]
fn a_result_account_that_the_builder_does_not_own_fails() {
    let (mut setup, member) = keypair_setup(INITIATE | VOTE).unwrap();
    let rent = result_rent(&setup.svm);
    let foreign = solana_account::Account {
        lamports: rent,
        data: vec![0; RESULT_ACCOUNT_LEN],
        owner: registry::ID,
        executable: false,
        rent_epoch: 0,
    };

    let plan = propose_plan(&setup, &member.pubkey()).unwrap();
    setup.svm.set_account(result_address(&member.pubkey()), foreign).unwrap();

    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();

    assert!(failed.is(RegistryError::WrongResultAccount), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), None);
}

/// The planner's cap covers the proposal's own accounts and the top-up. A cap without the top-up
/// fails.
#[test]
fn the_top_up_counts_against_the_step_rent_cap() {
    let (mut setup, member) = keypair_setup(INITIATE | VOTE).unwrap();
    let planned = planned_rent_cap(&propose_plan(&setup, &member.pubkey()).unwrap()).unwrap();
    let plan = transfer_proposal(&setup, &member.pubkey(), planned - result_rent(&setup.svm)).unwrap();
    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::RentCapExceeded), "{failed}");

    let plan = propose_plan(&setup, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();

    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
}

/// The test builder's transfer with a result account. No built instruction names the rent payer:
/// it pays only the top-up of the result account.
fn transfer_into_result() -> &'static str {
    let builder = test_builder::ID;
    let document = include_str!("../../../../testing/test-builder/fixtures/test-builder-transfer.json").replace(
        r#"      { "name": "to", "address": "{inputs.to}" }
    ],"#,
        &format!(
            r#"      {{ "name": "to", "address": "{{inputs.to}}" }},
      {{ "name": "system", "address": "11111111111111111111111111111111" }},
      {{
        "name": "result",
        "writable": true,
        "result": true,
        "address": {{ "pda": {{ "program": "{builder}", "seeds": [{{ "value": "result", "encoding": "utf8" }}, {{ "value": "{{payers.rent}}", "encoding": "address" }}] }} }}
      }}
    ],"#
        ),
    );

    Box::leak(document.into_boxed_str())
}

/// The test builder's result account of `rent_payer`.
fn builder_result(rent_payer: &Address) -> Address {
    Address::find_program_address(&[RESULT_SEED, rent_payer.as_ref()], &test_builder::ID).0
}

/// The plan of a 1 SOL transfer into the result account, whose rent `rent_payer` pays.
fn transfer_into_result_plan(setup: &crate::execute::Transfer, rent_payer: &Address) -> Result<Plan, Failure> {
    let text = setup.intent("test-builder-transfer", &system_program(), crate::svm::SOL);
    let documents = setup.published.compile(&text, &setup.fee_payer.pubkey())?.with_rent_payer(rent_payer);

    intents_program_testing::prepare(&setup.svm, &documents).map_err(|error| failure(format!("{error:?}")))
}

/// The rent payer is a payer of the step but no account of its built instructions. The planner's
/// cap still counts the top-up, and `execute` takes exactly the top-up from it.
#[test]
fn a_result_account_step_whose_rent_payer_no_instruction_names_counts_the_top_up() {
    let mut setup = crate::execute::Transfer::new(transfer_into_result()).unwrap();
    let rent_payer = crate::svm::funded(&mut setup.svm, crate::svm::SOL).unwrap();
    let plan = transfer_into_result_plan(&setup, &rent_payer.pubkey()).unwrap();
    let built = intents_program_testing::built(&plan);
    assert!(built
        .iter()
        .flat_map(|instruction| &instruction.accounts)
        .all(|meta| meta.address.0 != rent_payer.pubkey().to_bytes()));
    assert_eq!(planned_rent_cap(&plan).unwrap(), result_rent(&setup.svm));

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from, &rent_payer]).unwrap();

    let result = builder_result(&rent_payer.pubkey());
    assert_eq!(lamports(&setup.svm, &result), result_rent(&setup.svm));
    assert_eq!(lamports(&setup.svm, &rent_payer.pubkey()), crate::svm::SOL - result_rent(&setup.svm));
    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(crate::svm::SOL));
}

/// A top-up moves lamports from the rent payer, so a rent payer that does not sign fails the step
/// before the builder runs.
#[test]
fn a_top_up_for_a_rent_payer_that_cannot_sign_fails() {
    let mut setup = crate::execute::Transfer::new(transfer_into_result()).unwrap();
    let rent_payer = crate::svm::funded(&mut setup.svm, crate::svm::SOL).unwrap();
    let mut plan = transfer_into_result_plan(&setup, &rent_payer.pubkey()).unwrap();
    let execute = &mut plan.transaction.instructions[0];
    execute.accounts.iter_mut().filter(|meta| meta.address.0 == rent_payer.pubkey().to_bytes()).for_each(|meta| {
        meta.role = intents_spec::AccountRole::Writable;
    });

    let failed = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap_err();

    let execute_position = intents_program_testing::budget_instructions(plan.transaction.budget).len();
    assert_eq!(failed.error, format!("InstructionError({execute_position}, PrivilegeEscalation)"), "{failed}");
    assert_eq!(lamports(&setup.svm, &builder_result(&rent_payer.pubkey())), 0);
    assert_eq!(lamports(&setup.svm, &rent_payer.pubkey()), crate::svm::SOL);
}
