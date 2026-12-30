//! `check_render_v1`, called at the top level as a verifier calls it, with the `execute` call that
//! the owner's text covers. The principal is `from`, in an own scope that admits `solana.org` and
//! that nobody enforced. The step parts come from the planner, which renders them off chain.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the fixtures panic like the tests that call them"
)]

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{
    AccountMeta, Budget, Delivery, FrozenTransaction, IndexedInstructionsWriter, Instruction, Plan, PlanRequest,
};
use intents_planner::{RemoteAnswer, Transaction};
use intents_program_testing::{definitions, prepare_answering, prepare_request, Documents};
use intents_render::{bundle_text, MessagePart, RelayLine, StepText};
use intents_spec::registry::checks::{check_render_data, BundleForm, TextChecks};
use intents_spec::{AccountRole, MessageAge, MessageWindow, Now, StatedTimes, UnixSeconds};
use registry::RegistryError;

use crate::client::system_program;
use crate::execute::{single_plan, BundleTerms, TestStep, Transfer};
use crate::follows::{follow, scope_with};
use crate::intents::{spec_address, system_transfer};
use crate::svm::{failure, funded, send_plan, Failure, SOL};
use crate::vector::own_scope;
use crate::verify_remote::FROZEN_IMPLEMENTATION;
use crate::version_age::unapprove;

const NOW: i64 = 1_700_000_000;
const RELAY_FEE: u64 = 5_000;

pub struct Rendered {
    pub setup: Transfer,
}

impl Rendered {
    pub fn new() -> Self {
        Self::of(definitions::SYSTEM_TRANSFER)
    }

    pub fn of(implementation: &'static str) -> Self {
        let mut setup = Transfer::new(implementation).unwrap();
        let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = NOW;
        setup.svm.set_sysvar(&clock);
        own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
        own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();

        Self { setup }
    }

    /// `from` as the principal, with a window of a minute from now.
    pub fn terms(&self) -> BundleTerms {
        BundleTerms {
            principal: Some(self.setup.from.pubkey()),
            issued_at: now(),
            expires_at: Some(now() + 60),
            ..BundleTerms::default()
        }
    }

    /// The step of a transfer, with the publisher's organization, which the text names.
    pub fn step(&self, amount: u64) -> TestStep {
        let step = self.setup.step("system.token.transfer", &system_program(), amount).unwrap();

        TestStep { message_accounts: vec![spec_address(&self.setup.published.organization.address)], ..step }
    }

    /// The intent's part as the planner renders it for `from`, who signs the text that the registry
    /// checks.
    pub fn part(&self, amount: u64) -> MessagePart {
        let text = self.setup.intent("system.token.transfer", &system_program(), amount);
        let documents = self.setup.published.compile(&text, &self.setup.fee_payer.pubkey()).unwrap();
        let request = PlanRequest { reviewer: Some(spec_address(&self.setup.from.pubkey())), ..documents.request() };
        let plan = prepare_request(&self.setup.svm, &request, Vec::new()).unwrap();

        plan.intents[0].part.clone()
    }

    /// The bundle text of `parts` under `terms`, with no rent line: the fee payer pays the rent.
    pub fn text(&self, parts: &[MessagePart], terms: &BundleTerms) -> String {
        let steps: Vec<StepText<'_>> = parts.iter().map(|part| StepText { part, rent: None }).collect();
        let fee_payer = spec_address(&self.setup.fee_payer.pubkey());
        let relay = terms.relay_fee.map(|lamports| RelayLine { lamports, recipient: &fee_payer });
        let window = MessageWindow::new(
            StatedTimes { issued_at: UnixSeconds(terms.issued_at), expires_at: UnixSeconds(terms.expires_at.unwrap()) },
            Now(UnixSeconds(now())),
            MessageAge::DEFAULT,
        );

        bundle_text(&steps, relay, window.unwrap()).unwrap()
    }

    /// Fails unless `check_render_v1` returns `text`, which the owner signed. A verifier then checks
    /// the owner's signature over the returned text, so another text fails it.
    pub fn check(&mut self, bundle: &Plan, form: BundleForm, text: &str) -> Result<(), Failure> {
        let calls = bundle.transaction.instructions.iter().take(1);
        self.check_calls(calls, form, text)
    }

    /// [`Self::check`] under `WithItsExecute`, which leaves to `execute` the checks that it repeats.
    pub fn check_with_its_execute(&mut self, bundle: &Plan, form: BundleForm, text: &str) -> Result<(), Failure> {
        let calls = bundle.transaction.instructions.iter().take(1).collect();
        let call = RenderCall { principal: self.setup.from.pubkey(), accounts: Vec::new(), calls, form };
        let setup = &mut self.setup;
        let returned = rendered_text_under(&mut setup.svm, &setup.fee_payer, &call, TextChecks::WithItsExecute)?;

        compared(&returned, text)
    }

    pub fn check_calls<'i>(
        &mut self,
        calls: impl ExactSizeIterator<Item = &'i Instruction>,
        form: BundleForm,
        text: &str,
    ) -> Result<(), Failure> {
        check_calls(&mut self.setup.svm, &self.setup.fee_payer, &self.setup.from.pubkey(), calls, form, text)
    }
}

/// What a check failure says when the registry returns another text than the owner signed.
pub const TEXT_DIFFERS: &str = "the registry returns another text";

/// Calls `check_render_v1` for `principal`, with `calls` over the accounts that they name, each
/// readonly, and fails unless it returns `text`.
pub fn check_calls<'i>(
    svm: &mut LiteSVM,
    fee_payer: &Keypair,
    principal: &Address,
    calls: impl ExactSizeIterator<Item = &'i Instruction>,
    form: BundleForm,
    text: &str,
) -> Result<(), Failure> {
    let call = RenderCall { principal: *principal, accounts: Vec::new(), calls: calls.collect(), form };
    let returned = rendered_text(svm, fee_payer, &call)?;

    compared(&returned, text)
}

/// Fails unless the registry returned `text`.
fn compared(returned: &[u8], text: &str) -> Result<(), Failure> {
    match returned == text.as_bytes() {
        true => Ok(()),
        false => Err(failure(format!("{TEXT_DIFFERS}: {:?}", String::from_utf8_lossy(returned)))),
    }
}

/// A call of `check_render_v1` for `principal`: `calls` over `accounts`, which grow by each account
/// that the calls name.
pub struct RenderCall<'c> {
    pub principal: Address,
    pub accounts: Vec<intents_spec::Address>,
    pub calls: Vec<&'c Instruction>,
    pub form: BundleForm,
}

/// The text that `call` returns under every check. The same call under `WithItsExecute` must return
/// the same text.
pub fn rendered_text(svm: &mut LiteSVM, fee_payer: &Keypair, call: &RenderCall<'_>) -> Result<Vec<u8>, Failure> {
    let full = rendered_text_under(svm, fee_payer, call, TextChecks::Everything)?;
    let with_its_execute = rendered_text_under(svm, fee_payer, call, TextChecks::WithItsExecute);
    assert_eq!(with_its_execute.as_ref().ok(), Some(&full), "the text differs under WithItsExecute");

    Ok(full)
}

/// The text that `call` returns under `checks`.
pub fn rendered_text_under(
    svm: &mut LiteSVM,
    fee_payer: &Keypair,
    call: &RenderCall<'_>,
    checks: TextChecks,
) -> Result<Vec<u8>, Failure> {
    Ok(sent_check(svm, fee_payer, call, checks)?.return_data.data)
}

/// The compute units of `check_render_v1` for `call`, with every check.
pub fn render_units(svm: &mut LiteSVM, fee_payer: &Keypair, call: &RenderCall<'_>) -> Result<u64, Failure> {
    let sent = sent_check(svm, fee_payer, call, TextChecks::Everything)?;

    Ok(crate::svm::units_consumed(&sent.logs, &registry::ID).unwrap())
}

fn sent_check(
    svm: &mut LiteSVM,
    fee_payer: &Keypair,
    call: &RenderCall<'_>,
    checks: TextChecks,
) -> Result<anchor_v2_testing::litesvm::types::TransactionMetadata, Failure> {
    let plan = render_check_plan(fee_payer, call, checks)?;

    send_plan(svm, &plan, &[fee_payer])
}

/// The top-level call of `check_render_v1` that `call` makes under `checks`.
pub fn render_check_plan(fee_payer: &Keypair, call: &RenderCall<'_>, checks: TextChecks) -> Result<Plan, Failure> {
    let calls = call.calls.iter().copied();
    let writer =
        IndexedInstructionsWriter::new(call.accounts.clone(), calls).map_err(|error| failure(error.to_string()))?;
    let readonly = |address: &intents_spec::Address| AccountMeta { address: *address, role: AccountRole::Readonly };
    let data = check_render_data(&spec_address(&call.principal), call.form, checks, &writer.bytes)
        .map_err(|error| failure(format!("{error:?}")))?;
    let check = Instruction {
        program: spec_address(&registry::ID),
        accounts: writer.addresses.iter().map(readonly).collect(),
        data,
    };

    Ok(single_plan(spec_address(&fee_payer.pubkey()), check))
}

fn now() -> u64 {
    u64::try_from(NOW).unwrap()
}

#[test]
fn check_render_accepts_the_text_of_one_step_and_of_a_flow() {
    let mut rendered = Rendered::new();
    let terms = rendered.terms();
    let one = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let text = rendered.text(&[rendered.part(SOL)], &terms);
    rendered.check(&one, BundleForm::Steps, &text).unwrap();

    let flow = rendered.setup.bundle_with(&[rendered.step(SOL), rendered.step(2 * SOL)], &terms).unwrap();
    let text = rendered.text(&[rendered.part(SOL), rendered.part(2 * SOL)], &terms);

    rendered.check(&flow, BundleForm::Steps, &text).unwrap();
}

/// The registry returns the text in return data, which holds 1,024 bytes, so it refuses a longer
/// text by name. Ten transfers render about 1,100 bytes.
#[test]
fn check_render_refuses_a_text_longer_than_return_data() {
    let mut rendered = Rendered::new();
    let terms = rendered.terms();
    let steps: Vec<TestStep> = (1..=10).map(|amount| rendered.step(amount * SOL)).collect();
    let bundle = rendered.setup.bundle_with(&steps, &terms).unwrap();
    let parts: Vec<MessagePart> = (1..=10).map(|amount| rendered.part(amount * SOL)).collect();
    assert!(rendered.text(&parts, &terms).len() > 1_024);

    let failed = rendered.check(&bundle, BundleForm::Steps, "").unwrap_err();

    assert!(failed.is(RegistryError::TextTooLong), "{failed}");
}

/// Only the principal's own scope names the accounts that a text prints as `my vault` and `my scope`.
/// Another wallet's own scope, the principal's indexed scope and an empty account off the PDA fail.
#[test]
fn check_render_takes_only_the_principals_own_scope() {
    let mut rendered = Rendered::new();
    let terms = rendered.terms();
    let other = funded(&mut rendered.setup.svm, SOL).unwrap().pubkey();
    own_scope::create(&mut rendered.setup.svm, &rendered.setup.fee_payer, &other).unwrap();
    let indexed = crate::execute::create_indexed_scope(&mut rendered.setup.svm, &rendered.setup.from).unwrap();

    for stand_in in [own_scope::address(&other), indexed, Keypair::new().pubkey()] {
        let plan = crate::execute::with_own_scope_under(&rendered.setup, &stand_in, &terms).unwrap();
        let failed = rendered.check(&plan, BundleForm::Steps, "text").unwrap_err();

        assert!(failed.is(RegistryError::ScopeMissing), "{stand_in}: {failed}");
    }
}

/// A principal with no scope fails closed, even though `execute` would run its bundle.
#[test]
fn check_render_refuses_a_principal_without_a_scope() {
    let mut rendered = Rendered { setup: Transfer::new(definitions::SYSTEM_TRANSFER).unwrap() };
    let terms = BundleTerms { issued_at: 0, expires_at: Some(60), ..rendered.terms() };
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();

    let failed = rendered.check(&bundle, BundleForm::Steps, "text").unwrap_err();
    assert!(failed.is(RegistryError::ScopeMissing), "{failed}");

    let failed = rendered.check_with_its_execute(&bundle, BundleForm::Steps, "text").unwrap_err();
    assert!(failed.is(RegistryError::ScopeMissing), "{failed}");
}

/// `from` is a signer input that is neither the principal nor a new account.
#[test]
fn check_render_refuses_a_signer_input_that_is_another_key() {
    let mut rendered = Rendered::new();
    let other = funded(&mut rendered.setup.svm, SOL).unwrap();
    own_scope::create(&mut rendered.setup.svm, &rendered.setup.fee_payer, &other.pubkey()).unwrap();
    let scope =
        AccountMeta { address: spec_address(&own_scope::address(&other.pubkey())), role: AccountRole::Readonly };
    let terms = BundleTerms { principal: Some(other.pubkey()), accounts: vec![scope], ..rendered.terms() };
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    rendered.setup.from = other;

    let failed = rendered.check(&bundle, BundleForm::Steps, "text").unwrap_err();
    assert!(failed.is(RegistryError::UnexpectedSigner), "{failed}");

    let failed = rendered.check_with_its_execute(&bundle, BundleForm::Steps, "text").unwrap_err();
    assert!(failed.is(RegistryError::UnexpectedSigner), "{failed}");
}

#[test]
fn check_render_refuses_a_window_longer_than_the_scope_allows() {
    let mut rendered = Rendered::new();
    let longest = u64::from(MessageAge::DEFAULT.seconds());
    let terms = BundleTerms { expires_at: Some(now() + longest + 1), ..rendered.terms() };
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();

    let failed = rendered.check(&bundle, BundleForm::Steps, "text").unwrap_err();
    assert!(failed.is(RegistryError::IntentExpired), "{failed}");

    let failed = rendered.check_with_its_execute(&bundle, BundleForm::Steps, "text").unwrap_err();
    assert!(failed.is(RegistryError::IntentExpired), "{failed}");
}

#[test]
fn check_render_refuses_an_expired_window() {
    let mut rendered = Rendered::new();
    let terms = BundleTerms { issued_at: now() - 60, expires_at: Some(now()), ..rendered.terms() };
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();

    let failed = rendered.check(&bundle, BundleForm::Steps, "text").unwrap_err();

    assert!(failed.is(RegistryError::IntentExpired), "{failed}");
}

/// A fee-only form passes with no step, and either form fails against the other bundle.
#[test]
fn check_render_refuses_a_fee_only_form_with_steps_and_the_reverse() {
    let mut rendered = Rendered::new();
    let terms = BundleTerms { relay_fee: Some(RELAY_FEE), ..rendered.terms() };
    let fee_only = rendered.setup.bundle_with(&[], &terms).unwrap();
    let text = rendered.text(&[], &terms);
    rendered.check(&fee_only, BundleForm::FeeOnly, &text).unwrap();

    let failed = rendered.check(&fee_only, BundleForm::Steps, &text).unwrap_err();
    assert!(failed.is(RegistryError::WrongBundleForm), "{failed}");

    let stepped = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let failed = rendered.check(&stepped, BundleForm::FeeOnly, &text).unwrap_err();

    assert!(failed.is(RegistryError::WrongBundleForm), "{failed}");
}

/// `from`'s own scope is not enforced, and it follows a scope that refuses the transfer.
#[test]
fn check_render_checks_the_followed_scope_and_ignores_enforcement() {
    let mut rendered = Rendered::new();
    let refusing = scope_with(&mut rendered.setup, &["org:chewing.glass"]);
    follow(&mut rendered.setup.svm, &rendered.setup.from.pubkey(), &refusing);
    let followed = AccountMeta { address: spec_address(&refusing), role: AccountRole::Readonly };
    let terms = BundleTerms { accounts: vec![followed], ..rendered.terms() };
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let text = rendered.text(&[rendered.part(SOL)], &terms);

    let failed = rendered.check(&bundle, BundleForm::Steps, &text).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");

    let failed = rendered.check_with_its_execute(&bundle, BundleForm::Steps, &text).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
}

/// The text check reads the restrictions of the scope, whichever entry allows the step.
#[test]
fn check_render_refuses_a_step_that_a_restriction_denies() {
    let mut rendered = Rendered::new();
    let terms = rendered.terms();
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let text = rendered.text(&[rendered.part(SOL)], &terms);
    rendered.check(&bundle, BundleForm::Steps, &text).unwrap();

    let deny = registry::ScopeEntryArgs {
        rule: "interface:solana.org/token.transfer@^1".into(),
        limits: Vec::new(),
        interface: None,
        implementation: None,
        effect: 1,
    };
    let from = rendered.setup.from.insecure_clone();
    crate::execute::change_own_scope(&mut rendered.setup.svm, &from, registry::ScopeUpdate::Widen(vec![deny]), &[])
        .unwrap();

    let failed = rendered.check(&bundle, BundleForm::Steps, &text).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
}

#[test]
fn check_render_refuses_a_call_that_is_not_execute() {
    let mut rendered = Rendered::new();
    let transfer = system_transfer(&rendered.setup.from.pubkey(), &rendered.setup.to.pubkey(), SOL);
    let failed = rendered.check_calls([&transfer].into_iter(), BundleForm::Steps, "text").unwrap_err();
    assert!(failed.is(RegistryError::WrongInstruction), "{failed}");

    let terms = rendered.terms();
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let execute = &bundle.transaction.instructions[0];
    let failed = rendered.check_calls([execute, execute].into_iter(), BundleForm::Steps, "text").unwrap_err();

    assert!(failed.is(RegistryError::WrongInstruction), "{failed}");
}

/// A provider's whole transaction is a recipe that `execute` cannot build, so the text check refuses
/// it before the owner signs a text that cannot run.
#[test]
fn check_render_refuses_a_step_that_execute_cannot_build() {
    let mut rendered = Rendered::of(FROZEN_IMPLEMENTATION);
    let terms = rendered.terms();
    let setup = &rendered.setup;
    let text = setup.intent("remote-transfer", &system_program(), SOL);
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let step = setup.supplied_step(&text, vec![transfer.clone()], false).unwrap();
    let step = TestStep { message_accounts: vec![spec_address(&setup.published.organization.address)], ..step };
    let bundle = setup.bundle_with(&[step], &terms).unwrap();

    let documents = setup.published.compile(&text, &setup.fee_payer.pubkey()).unwrap();
    let documents = Documents { delivery: Delivery::BuiltOnly, ..documents };
    let transaction = Transaction {
        fee_payer: spec_address(&setup.fee_payer.pubkey()),
        instructions: vec![transfer],
        budget: Budget::UNMEASURED,
        priority_fee_lamports: 0,
    };

    let frozen = FrozenTransaction { message: vec![1], transaction, lookup_tables: Vec::new(), signatures: Vec::new() };
    let answer = RemoteAnswer::transaction(frozen, Vec::new());
    let plan = prepare_answering(&setup.svm, &[&documents], vec![answer]).unwrap();
    let part = plan.intents[0].part.clone();
    // A built-only plan states no onchain check and no principal. The registry renders the checks of
    // `execute`, and prints its principal as `my vault`.
    let details = part.details.replace("Checked: none (simulation only)", "Checked: guarantees, programs");
    let outcome = part.outcome.replace(&rendered.setup.from.pubkey().to_string(), "\"my vault\"");
    let owner_text = rendered.text(&[MessagePart { details, outcome, ..part }], &terms);

    let failed = rendered.check(&bundle, BundleForm::Steps, &owner_text).unwrap_err();
    assert!(failed.is(RegistryError::WrongRecipeKind), "{failed}");

    let failed = rendered.setup.send(&bundle).unwrap_err();
    assert!(failed.is(RegistryError::WrongRecipeKind), "{failed}");

    // The build is a check that `execute` repeats, so the text pass leaves it to `execute`.
    rendered.check_with_its_execute(&bundle, BundleForm::Steps, &owner_text).unwrap();
}

/// No text check waives the approval. `execute` checks it under the enforced scope's cutoff, so the
/// text pass keeps it under both values.
#[test]
fn check_render_refuses_an_unapproved_version_under_both_values() {
    let mut rendered = Rendered::new();
    let terms = rendered.terms();
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let text = rendered.text(&[rendered.part(SOL)], &terms);
    unapprove(&mut rendered.setup);

    let failed = rendered.check(&bundle, BundleForm::Steps, &text).unwrap_err();
    assert!(failed.is(RegistryError::NotApproved), "{failed}");

    let failed = rendered.check_with_its_execute(&bundle, BundleForm::Steps, &text).unwrap_err();
    assert!(failed.is(RegistryError::NotApproved), "{failed}");
}

/// `bundle` with `account` in place of the step's recipient, which the step's table derives from the
/// intent.
fn with_recipient(bundle: &Plan, recipient: &Address, account: &Address) -> Plan {
    let mut swapped = bundle.clone();
    let execute = &mut swapped.transaction.instructions[0];
    let metas = execute.accounts.iter_mut().filter(|meta| meta.address == spec_address(recipient));
    metas.for_each(|meta| meta.address = spec_address(account));

    swapped
}

/// No message or name can print an account of the table, so the text prints the recipient from the
/// intent. Under `WithItsExecute` a passed account that is not the derived one renders the owner's
/// text, and `execute` refuses it.
#[test]
fn check_render_with_its_execute_leaves_a_swapped_account_to_execute() {
    let mut rendered = Rendered::new();
    let terms = rendered.terms();
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let text = rendered.text(&[rendered.part(SOL)], &terms);
    let swapped = with_recipient(&bundle, &rendered.setup.to.pubkey(), &Keypair::new().pubkey());

    let failed = rendered.check(&swapped, BundleForm::Steps, &text).unwrap_err();
    assert!(failed.is(RegistryError::WrongRecipeAccount), "{failed}");

    rendered.check_with_its_execute(&swapped, BundleForm::Steps, &text).unwrap();
    let failed = rendered.setup.send(&swapped).unwrap_err();
    assert!(failed.is(RegistryError::WrongRecipeAccount), "{failed}");
}

/// `system.token.transfer.memo` with a name of the recipient that its memo labels. The registry
/// renders the names before the message.
fn named_by_memo() -> &'static str {
    let document =
        include_str!("../../../../../definitions/solana.org/compiled/implementations/system/token/transfer/memo.json");
    let mut json: serde_json::Value = serde_json::from_str(document).unwrap();
    json["names"] = serde_json::json!([{ "address": "{inputs.to}", "label": "{inputs.memo}" }]);

    Box::leak(json.to_string().into_boxed_str())
}

/// A name whose label prints a string input that reads as an own label would read as the signer's
/// vault, so the planner and the registry refuse the text.
#[test]
fn a_name_rendered_from_an_own_label_text_is_refused() {
    let mut rendered = Rendered::of(named_by_memo());
    let terms = rendered.terms();
    let setup = &rendered.setup;
    let text = |memo: &str| {
        format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/token.transfer@^1",
                 "implementation": "solana.org/system.token.transfer.memo@^1",
                 "inputs": {{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{SOL}", "memo": "{memo}" }} }}"#,
            setup.from.pubkey(),
            setup.to.pubkey(),
        )
    };
    let planned = |memo: &str| {
        let documents = setup.published.compile(&text(memo), &setup.fee_payer.pubkey()).unwrap();
        intents_program_testing::prepare(&setup.svm, &documents.built_only())
    };

    let refused = planned("my vault").unwrap_err();
    assert!(refused.to_string().contains(r#"reads as "my vault""#), "{refused}");
    let named = planned("my vaulx").unwrap();
    assert!(named.message.contains(&format!("{} (", setup.to.pubkey())), "{}", named.message);

    let mut built = planned("my vaulx").unwrap().transaction.instructions;
    for instruction in &mut built {
        while let Some(at) = instruction.data.windows(8).position(|window| window == b"my vaulx") {
            instruction.data[at..at + 8].copy_from_slice(b"my vault");
        }
    }
    let step = setup.supplied_step(&text("my vault"), built, false).unwrap();
    let step = TestStep { message_accounts: vec![spec_address(&setup.published.organization.address)], ..step };
    let bundle = setup.bundle_with(&[step], &terms).unwrap();

    let failed = rendered.check(&bundle, BundleForm::Steps, "text").unwrap_err();
    assert!(failed.is(RegistryError::BadMessage), "{failed}");
}
