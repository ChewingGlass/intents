//! The rules of an input that reads a measured output of an earlier step of `execute`.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_compiler::Catalog;
use intents_planner::{AccountMeta, Instruction, Plan, PlanError, PlanRequest, RemoteAnswer};
use intents_program_testing::{definitions, prepare_answering, prepare_request, Documents};
use intents_spec::invocation::execute_args::{AccountSlot, ChainedInputV1, ExecuteArgsView, StepView};
use intents_spec::wire::DocumentKind;
use intents_spec::{AccountRole, Index, Intent};
use registry::RegistryError;

use crate::fixture::{DocumentTarget, Organization};
use crate::intents::{catalog, report, spec_address, system_transfer};
use crate::svm::{failure, funded, lamports, send_plan, svm, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount, TOKEN_PROGRAM};
use crate::verify_remote;

/// [`with_stated_chain`], where the intent states zero for each input of `references`. The intent of
/// `plan` holds an estimate, because the planner builds the step before the signature.
pub fn with_chain(plan: &Plan, step: usize, references: &[ChainedInputV1]) -> Result<Plan, Failure> {
    let stated = step_of(plan, step)?;
    let intent = with_zero(stated.intent, references)?;

    with_step(plan, step, StepView { intent: &intent, chained: Some(references), ..stated })
}

/// `plan` with `references` in step `step` of its `execute`, whose intent keeps its amounts.
pub fn with_stated_chain(plan: &Plan, step: usize, references: &[ChainedInputV1]) -> Result<Plan, Failure> {
    let stated = step_of(plan, step)?;

    with_step(plan, step, StepView { chained: Some(references), ..stated })
}

/// `intent` with zero for each input of `references`.
pub fn with_zero(intent: &[u8], references: &[ChainedInputV1]) -> Result<Vec<u8>, Failure> {
    let parsed = Intent::parse(intent).map_err(unparsed)?;
    let ranges = references.iter().map(|reference| parsed.input_range(reference.input.into()).map_err(unparsed));
    let mut zeroed = intent.to_vec();

    for range in ranges {
        zeroed.get_mut(range?).ok_or_else(|| failure("no input".into()))?.fill(0);
    }

    Ok(zeroed)
}

fn step_of(plan: &Plan, step: usize) -> Result<StepView<'_>, Failure> {
    let execute = plan.transaction.instructions.get(execute_position(plan)?).ok_or_else(no_execute)?;

    execute_args(&execute.data)?.steps.get(step).copied().ok_or_else(|| failure("no step".into()))
}

/// `plan` with `replacement` as step `step` of its `execute`.
fn with_step(plan: &Plan, step: usize, replacement: StepView<'_>) -> Result<Plan, Failure> {
    let (mut chained, position) = (plan.clone(), execute_position(plan)?);
    let execute = chained.transaction.instructions.get_mut(position).ok_or_else(no_execute)?;

    let data = execute.data.clone();
    let args = execute_args(&data)?;
    let steps = args.steps.iter().copied().enumerate().map(|(position, stated)| match position == step {
        true => replacement,
        false => stated,
    });
    execute.data = ExecuteArgsView { steps: steps.collect(), ..args }.instruction_data().map_err(unparsed)?;

    Ok(chained)
}

/// `plan` with a relay fee that `principal`, the declared principal of its `execute`, pays.
fn with_relay_fee(plan: &Plan, principal: &Address, lamports: u64) -> Result<Plan, Failure> {
    let (mut relayed, position) = (plan.clone(), execute_position(plan)?);
    let execute = relayed.transaction.instructions.get_mut(position).ok_or_else(no_execute)?;
    let mut step_accounts = execute.accounts.iter().skip(EXECUTE_ACCOUNTS);
    let slot = step_accounts.position(|meta| meta.address == spec_address(principal));
    let slot = slot.and_then(|slot| u8::try_from(slot).ok()).ok_or_else(|| failure("no principal".into()))?;

    let data = execute.data.clone();
    let terms =
        ExecuteArgsView { principal: Some(AccountSlot::new(slot)), relay_fee: Some(lamports), ..execute_args(&data)? };
    execute.data = terms.instruction_data().map_err(unparsed)?;

    Ok(relayed)
}

fn execute_position(plan: &Plan) -> Result<usize, Failure> {
    let position = plan.transaction.instructions.iter().position(|call| call.data.starts_with(&intents_spec::EXECUTE));

    position.ok_or_else(no_execute)
}

fn no_execute() -> Failure {
    failure("no execute".into())
}

fn execute_args(data: &[u8]) -> Result<ExecuteArgsView<'_>, Failure> {
    ExecuteArgsView::parse(data.get(intents_spec::EXECUTE.len()..).unwrap_or_default()).map_err(unparsed)
}

fn unparsed(error: intents_spec::SpecError) -> Failure {
    failure(format!("{error:?}"))
}

/// The fee payer, the rent payer and the System program come before the accounts of the steps.
const EXECUTE_ACCOUNTS: usize = 3;
const NATIVE: Address = Address::new_from_array([0; 32]);
const REMOTE_EARN: &str = "solana.org/test-remote-earn";

/// A step where `payer` pays `owner`. Measured outputs 0 and 1 measure the same holding, output 2 is a
/// decrease, output 3 is an increase of another owner, and output 4 has no binding.
pub const EARN: &str = r#"{
  "spec": "intents@1",
  "kind": "interface",
  "id": "solana.org/test.earn",
  "version": "1.0.0",
  "inputs": [
    { "name": "payer", "type": "address", "signer": true },
    { "name": "owner", "type": "address", "signer": true },
    { "name": "other", "type": "address" },
    { "name": "mint", "type": "mint" },
    { "name": "amount", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } },
    { "name": "minOut", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } }
  ],
  "outputs": [],
  "display": "{inputs.payer} pays {inputs.amount} {inputs.mint}, at least {inputs.minOut} to {inputs.owner}, the rest to {inputs.other}",
  "measuredOutputs": [
    { "name": "received", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } },
    { "name": "gained", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } },
    { "name": "spent", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } },
    { "name": "givenAway", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } },
    { "name": "unbound", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } }
  ],
  "postConditions": [
    { "outflow": { "from": "{inputs.payer}", "mint": "{inputs.mint}", "max": "{inputs.amount}" } },
    { "inflow": { "to": "{inputs.owner}", "mint": "{inputs.mint}", "min": "{inputs.minOut}" } }
  ]
}"#;

pub const EARN_REMOTELY: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "solana.org/test-remote-earn",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "solana.org/test.earn@^1",
  "message": "{inputs.payer} pays {inputs.amount} of {inputs.mint}, at least {inputs.minOut} to {inputs.owner}, the rest to {inputs.other}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/earn", "returns": "instructions" },
  "measured": {
    "received": { "delta": { "owner": "{inputs.owner}", "mint": "{inputs.mint}" } },
    "gained": { "delta": { "owner": "{inputs.owner}", "mint": "{inputs.mint}" } },
    "spent": { "delta": { "owner": "{inputs.payer}", "mint": "{inputs.mint}", "direction": "decrease" } },
    "givenAway": { "delta": { "owner": "{inputs.other}", "mint": "{inputs.mint}" } }
  },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111", "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"] }
  ]
}"#;

/// A transfer whose `amount` is also the maximum outflow of a second mint. `note` limits nothing.
pub const SPEND: &str = r#"{
  "spec": "intents@1",
  "kind": "interface",
  "id": "solana.org/test.spend",
  "version": "1.0.0",
  "inputs": [
    { "name": "owner", "type": "address", "signer": true },
    { "name": "to", "type": "address" },
    { "name": "mint", "type": "mint" },
    { "name": "second", "type": "mint" },
    { "name": "amount", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } },
    { "name": "note", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } }
  ],
  "outputs": [],
  "display": "Send {inputs.amount} {inputs.mint} and {inputs.second} from {inputs.owner} to {inputs.to}, note {inputs.note}",
  "postConditions": [
    { "outflow": { "from": "{inputs.owner}", "mint": "{inputs.mint}", "max": "{inputs.amount}" } },
    { "outflow": { "from": "{inputs.owner}", "mint": "{inputs.second}", "max": "{inputs.amount}" } }
  ]
}"#;

/// The implementation refuses an `amount` below 60 and a `note` of zero.
pub const SPEND_SOL: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "solana.org/test-spend-sol",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "solana.org/test.spend@^1",
  "applies": [
    { "value": "{inputs.amount}", "atLeast": "60", "message": "the amount is below 60" },
    { "value": "{inputs.note}", "atLeast": "1", "message": "the note is zero" }
  ],
  "message": "send {inputs.amount} of {inputs.mint} and of {inputs.second} from {inputs.owner} to {inputs.to}; note {inputs.note}",
  "recipe": {
    "kind": "static",
    "accounts": [
      { "name": "owner", "address": "{inputs.owner}", "writable": true, "signer": true },
      { "name": "to", "address": "{inputs.to}", "writable": true }
    ],
    "instructions": [
      {
        "program": "11111111111111111111111111111111",
        "accounts": ["owner", "to"],
        "data": [
          { "value": "02000000", "encoding": "hex" },
          { "value": "{inputs.amount}", "encoding": "u64le" }
        ]
      }
    ]
  }
}"#;

/// The positions of the inputs that the tests chain.
pub mod input {
    pub const TRANSFER_TO: u8 = 1;
    pub const TRANSFER_AMOUNT: u8 = 3;
    pub const SPEND_AMOUNT: u8 = 4;
    pub const SPEND_NOTE: u8 = 5;
}

pub mod measured {
    pub const RECEIVED: u8 = 0;
    pub const GAINED: u8 = 1;
    pub const SPENT: u8 = 2;
    pub const GIVEN_AWAY: u8 = 3;
    pub const UNBOUND: u8 = 4;
}

struct Wallets {
    svm: LiteSVM,
    organization: Organization,
    catalog: Catalog,
    fee_payer: Keypair,
    payer: Keypair,
    owner: Keypair,
    to: Address,
    token: Address,
}

impl Wallets {
    /// The payer and the owner each hold 10 SOL and 1,000 of a token.
    fn new() -> Result<Self, Failure> {
        let mut svm = svm()?;
        let organization = Organization::create(&mut svm, "solana.org")?;
        let catalog = catalog(&organization);
        let [fee_payer, payer, owner] = [(); 3].map(|()| funded(&mut svm, 10 * SOL));
        let (fee_payer, payer, owner) = (fee_payer?, payer?, owner?);
        let to = funded(&mut svm, SOL)?.pubkey();

        let token = Address::new_unique();
        set_mint(&mut svm, &token, 0)?;
        for holder in [payer.pubkey(), owner.pubkey(), to] {
            let amount = if holder == to { 0 } else { 1_000 };
            set_token_account(&mut svm, &associated_token_account(&holder, &token), &token, &holder, amount)?;
        }

        let mut wallets = Self { svm, organization, catalog, fee_payer, payer, owner, to, token };
        wallets.publish(EARN, &[EARN_REMOTELY])?;
        wallets.publish(SPEND, &[SPEND_SOL])?;
        let transfers = [definitions::SYSTEM_TRANSFER, definitions::SPL_TOKEN_TRANSFER, verify_remote::IMPLEMENTATION];
        wallets.publish(definitions::TOKEN_TRANSFER, &transfers)?;

        Ok(wallets)
    }

    fn publish(&mut self, interface: &str, implementations: &[&str]) -> Result<(), Failure> {
        let compiled = self.catalog.compile_interface(interface).map_err(report)?;
        let (name, document) = (compiled.id.name.clone(), compiled.bytes.clone());
        let interface_index = self.organization.index(DocumentKind::Interface, &name);
        self.organization.publish_head(&mut self.svm, &name, &document)?;

        for implementation in implementations {
            let compiled = self.catalog.compile_implementation(implementation).map_err(report)?;
            let (name, document) = (compiled.id.name.clone(), compiled.bytes.clone());
            self.organization.publish(&mut self.svm, &name, &document, Some(interface_index))?;
            let index = self.organization.index(DocumentKind::Implementation, &name);
            let approval = self.organization.approval(&interface_index, &index);
            self.organization.approve(&mut self.svm, &approval, &DocumentTarget::of(&document)?.version)?;
        }

        Ok(())
    }

    fn documents(&self, interface: &str, implementation: &str, inputs: &str) -> Result<Documents, Failure> {
        let implementation = implementation.trim_start_matches("solana.org/");
        let text = format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/{interface}@^1",
                "implementation": "solana.org/{implementation}@^1", "inputs": {inputs} }}"#
        );

        Ok(Documents::from_compiled(self.catalog.compile_intent(&text).map_err(report)?, &self.fee_payer.pubkey()))
    }

    fn earn(&self, mint: &Address, min_out: u64) -> Result<Documents, Failure> {
        let inputs = format!(
            r#"{{ "payer": "{}", "owner": "{}", "other": "{}", "mint": "{mint}", "amount": "{SOL}",
                  "minOut": "{min_out}" }}"#,
            self.payer.pubkey(),
            self.owner.pubkey(),
            self.to,
        );

        self.documents("test.earn", REMOTE_EARN, &inputs)
    }

    fn transfer(
        &self,
        implementation: &str,
        from: &Keypair,
        mint: &Address,
        amount: u64,
    ) -> Result<Documents, Failure> {
        let inputs = format!(
            r#"{{ "from": "{}", "to": "{}", "mint": "{mint}", "amount": "{amount}" }}"#,
            from.pubkey(),
            self.to
        );

        self.documents("token.transfer", implementation, &inputs)
    }

    fn transfer_sol(&self, amount: u64) -> Result<Documents, Failure> {
        self.transfer("system.token.transfer", &self.owner, &NATIVE, amount)
    }

    fn spend(&self, second: &Address, amount: u64) -> Result<Documents, Failure> {
        let inputs = format!(
            r#"{{ "owner": "{}", "to": "{}", "mint": "{NATIVE}", "second": "{second}", "amount": "{amount}",
                  "note": "{amount}" }}"#,
            self.owner.pubkey(),
            self.to,
        );

        self.documents("test.spend", "test-spend-sol", &inputs)
    }

    /// `intents` in one `execute`, where the endpoint of each remote step answers with the next of
    /// `answers`.
    fn plan(&self, intents: &[&Documents], answers: Vec<Vec<Instruction>>) -> Result<Plan, Failure> {
        let answers = answers.into_iter().map(|calls| RemoteAnswer::instructions(calls, Vec::new())).collect();

        prepare_answering(&self.svm, intents, answers).map_err(|error| failure(error.to_string()))
    }

    /// `plan` with the owner as the declared principal, so its own scope leads the remaining accounts.
    fn plan_as_owner(&self, intents: &[&Documents], answers: Vec<Vec<Instruction>>) -> Result<Plan, Failure> {
        let answers = answers.into_iter().map(|calls| RemoteAnswer::instructions(calls, Vec::new())).collect();
        let first = intents.first().ok_or_else(|| failure("no intent".into()))?;
        let request = PlanRequest {
            intents: intents.iter().map(|documents| documents.as_intent()).collect(),
            principal: Some(spec_address(&self.owner.pubkey())),
            reviewer: Some(spec_address(&self.owner.pubkey())),
            ..first.request()
        };

        prepare_request(&self.svm, &request, answers).map_err(|error| failure(error.to_string()))
    }

    fn pays(&self, lamports: u64) -> Instruction {
        system_transfer(&self.payer.pubkey(), &self.owner.pubkey(), lamports)
    }

    fn send(&mut self, plan: &Plan) -> Result<(), Failure> {
        self.send_measured(plan).map(drop)
    }

    /// Sends `plan`, and returns its compute units.
    fn send_measured(&mut self, plan: &Plan) -> Result<u64, Failure> {
        let instructions = &plan.transaction.instructions;
        let accounts = instructions.iter().flat_map(|instruction| &instruction.accounts).collect::<Vec<_>>();
        let signs = |key: &&Keypair| {
            accounts.iter().any(|meta| meta.address == spec_address(&key.pubkey()) && meta.role.signer())
        };
        let signers = [&self.fee_payer, &self.payer, &self.owner].into_iter().filter(signs).collect::<Vec<_>>();

        send_plan(&mut self.svm, plan, &signers).map(|sent| sent.compute_units_consumed)
    }

    /// Asserts that a transfer after a step that adds 70 fails with `error` when its inputs are
    /// `references`.
    fn assert_transfer_refused(&mut self, references: &[ChainedInputV1], error: RegistryError) -> Result<(), Failure> {
        let intents = [&self.earn(&NATIVE, 50)?, &self.transfer_sol(50)?];
        let plan = self.plan(&intents, vec![vec![self.pays(70)]])?;

        self.assert_refused(&with_chain(&plan, 1, references)?, error);

        Ok(())
    }

    fn assert_refused(&mut self, plan: &Plan, error: RegistryError) {
        let expected = anchor_lang::Error::from(error);
        let failed = self.send(plan).err().map(|failed| failed.error).unwrap_or_default();

        assert!(failed.contains(&format!(", {expected:?})")), "expected {expected:?}, got `{failed}`");
    }
}

/// Input `input` reads measured output `output` of step `step`.
pub const fn reads(input: u8, step: u8, output: u8) -> ChainedInputV1 {
    ChainedInputV1 { input: Index::new(input), step: Index::new(step), output: Index::new(output) }
}

/// An `applies` check of the implementation refused the step.
pub fn failed_applies(failed: &Failure) -> bool {
    failed.is(RegistryError::RecipeRefused) && failed.logs.iter().any(|line| line.contains("AppliesFailed"))
}

pub const AMOUNT_OF_FIRST: ChainedInputV1 = ChainedInputV1 {
    input: Index::new(input::TRANSFER_AMOUNT),
    step: Index::new(0),
    output: Index::new(measured::RECEIVED),
};

#[test]
fn a_chain_spends_the_tokens_that_the_source_added() {
    let mut wallets = Wallets::new().unwrap();
    let token = wallets.token;
    let account = |owner: &Address| associated_token_account(owner, &token);
    let [payer, owner, to] = [wallets.payer.pubkey(), wallets.owner.pubkey(), wallets.to].map(|owner| account(&owner));
    let pays = token_transfer(&payer, &owner, &wallets.payer.pubkey(), 70);
    let sink = wallets.transfer("splToken.transfer", &wallets.owner, &token, 50).unwrap();
    let plan = wallets.plan(&[&wallets.earn(&token, 50).unwrap(), &sink], vec![vec![pays]]).unwrap();

    wallets.send(&with_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap()).unwrap();

    assert_eq!(token_amount(&wallets.svm, &to), Some(70));
    assert_eq!(token_amount(&wallets.svm, &owner), Some(1_000));
}

/// The compute that a chain from a balance increase adds to the same two steps. `chained_field.rs`
/// measures a chain from a field the same way.
#[test]
fn measure_a_chained_balance_step() {
    let mut wallets = Wallets::new().unwrap();
    let intents = [&wallets.earn(&NATIVE, 50).unwrap(), &wallets.transfer_sol(50).unwrap()];
    let plan = wallets.plan(&intents, vec![vec![wallets.pays(70)]]).unwrap();
    let unchained = wallets.plan(&intents, vec![vec![wallets.pays(70)]]).unwrap();

    let chained_units = wallets.send_measured(&with_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap()).unwrap();
    let unchained_units = wallets.send_measured(&unchained).unwrap();

    println!("MEASURE chained balance: {chained_units} CU, {unchained_units} CU with the same steps unchained");
}

/// Another holder deposits 30 while the source step runs. The chain spends the deposit too.
#[test]
fn a_deposit_of_another_holder_in_the_source_step_adds_to_the_amount() {
    let mut wallets = Wallets::new().unwrap();
    let (token, payer, depositor) = (wallets.token, wallets.payer.pubkey(), Address::new_unique());
    let account = |owner: &Address| associated_token_account(owner, &token);
    let [source, owner, to] = [payer, wallets.owner.pubkey(), wallets.to].map(|owner| account(&owner));
    let deposit = account(&depositor);
    set_token_account(&mut wallets.svm, &deposit, &token, &depositor, 30).unwrap();
    delegate(&mut wallets.svm, &deposit, &payer, 30).unwrap();

    let answer = [(source, 70), (deposit, 30)].map(|(from, amount)| token_transfer(&from, &owner, &payer, amount));
    let sink = wallets.transfer("splToken.transfer", &wallets.owner, &token, 50).unwrap();
    let plan = wallets.plan(&[&wallets.earn(&token, 50).unwrap(), &sink], vec![answer.to_vec()]).unwrap();
    wallets.send(&with_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap()).unwrap();

    assert_eq!(token_amount(&wallets.svm, &to), Some(100));
    assert_eq!(token_amount(&wallets.svm, &owner), Some(1_000));
}

/// Lets `key` send `allowance` from the token account at `address`.
fn delegate(svm: &mut LiteSVM, address: &Address, key: &Address, allowance: u64) -> Result<(), Failure> {
    let mut account = svm.get_account(address).ok_or_else(|| failure("the account is absent".to_owned()))?;
    account.data.splice(72..108, [&1u32.to_le_bytes(), key.as_ref()].concat());
    account.data.splice(121..129, allowance.to_le_bytes());

    svm.set_account(*address, account).map_err(|error| failure(format!("{error:?}")))
}

/// The owner receives SOL before `execute` and in a middle step. Neither is in the amount.
#[test]
fn a_transfer_outside_the_source_step_adds_nothing() {
    let mut wallets = Wallets::new().unwrap();
    let earn = wallets.earn(&NATIVE, 50).unwrap();
    let sink = wallets.transfer_sol(50).unwrap();
    let mut plan = wallets.plan(&[&earn, &earn, &sink], vec![vec![wallets.pays(70)], vec![wallets.pays(900)]]).unwrap();
    plan.transaction.instructions.insert(0, wallets.pays(3_000));
    let [owner, to] = [wallets.owner.pubkey(), wallets.to].map(|address| lamports(&wallets.svm, &address));

    wallets.send(&with_chain(&plan, 2, &[AMOUNT_OF_FIRST]).unwrap()).unwrap();

    assert_eq!(lamports(&wallets.svm, &wallets.to), to + 70);
    assert_eq!(lamports(&wallets.svm, &wallets.owner.pubkey()), owner + 900 + 3_000);
}

/// The chain spends all that its source added, so the relay fee needs other SOL of the principal.
#[test]
fn the_relay_fee_comes_from_sol_that_no_input_spends() {
    let mut wallets = Wallets::new().unwrap();
    let owner = wallets.owner.pubkey();
    let rent = wallets.svm.minimum_balance_for_rent_exemption(0);
    wallets.svm.set_account(owner, solana_account::Account { lamports: rent, ..Default::default() }).unwrap();
    let (earn, sink) = (wallets.earn(&NATIVE, 50).unwrap(), wallets.transfer_sol(50).unwrap());
    let to = lamports(&wallets.svm, &wallets.to);

    let plan = wallets.plan_as_owner(&[&earn, &sink], vec![vec![wallets.pays(SOL)]]).unwrap();
    let relayed = with_relay_fee(&with_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap(), &owner, 5_000).unwrap();
    let failed = wallets.send(&relayed).unwrap_err();
    assert!(failed.error.contains("InsufficientFundsForRent"), "{failed}");

    let answers = vec![vec![wallets.pays(SOL)], vec![wallets.pays(5_000)]];
    let plan = wallets.plan_as_owner(&[&earn, &earn, &sink], answers).unwrap();
    let relayed = with_relay_fee(&with_chain(&plan, 2, &[AMOUNT_OF_FIRST]).unwrap(), &owner, 5_000).unwrap();
    wallets.send(&relayed).unwrap();
    assert_eq!(lamports(&wallets.svm, &wallets.to), to + SOL);
    assert_eq!(lamports(&wallets.svm, &owner), rent);
}

/// The source step also closes a token account of the owner. Its rent was the owner's before.
#[test]
fn sol_from_an_account_that_the_owner_controls_adds_nothing() {
    let mut wallets = Wallets::new().unwrap();
    let owner = wallets.owner.pubkey();
    let closed = Address::new_unique();
    set_token_account(&mut wallets.svm, &closed, &wallets.token, &owner, 0).unwrap();
    let rent = lamports(&wallets.svm, &closed);
    let intents = [&wallets.earn(&NATIVE, 50).unwrap(), &wallets.transfer_sol(50).unwrap()];
    let plan = wallets.plan(&intents, vec![vec![wallets.pays(70), close_account(&closed, &owner)]]).unwrap();
    let [before, to] = [owner, wallets.to].map(|address| lamports(&wallets.svm, &address));

    wallets.send(&with_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap()).unwrap();

    assert_eq!(lamports(&wallets.svm, &wallets.to), to + 70);
    assert_eq!(lamports(&wallets.svm, &owner), before + rent);
}

/// The source step only closes a token account of the owner, so the owner gains nothing.
#[test]
fn a_step_that_adds_nothing_cannot_feed_a_chain() {
    let mut wallets = Wallets::new().unwrap();
    let owner = wallets.owner.pubkey();
    let closed = Address::new_unique();
    set_token_account(&mut wallets.svm, &closed, &wallets.token, &owner, 0).unwrap();
    let intents = [&wallets.earn(&NATIVE, 50).unwrap(), &wallets.transfer_sol(50).unwrap()];
    let plan = wallets.plan(&intents, vec![vec![close_account(&closed, &owner)]]).unwrap();

    wallets.assert_refused(&with_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap(), RegistryError::ChainSourceUnmeasured);
}

#[test]
fn an_output_that_is_no_increase_is_refused() {
    let mut wallets = Wallets::new().unwrap();
    for output in [measured::SPENT, measured::UNBOUND] {
        let reference = reads(input::TRANSFER_AMOUNT, 0, output);
        wallets.assert_transfer_refused(&[reference], RegistryError::ChainSourceUnmeasured).unwrap();
    }
}

/// The text prints no stated amount, so an intent that states one is refused, even when it is the
/// amount that the source adds.
#[test]
fn a_stated_amount_is_refused() {
    let mut wallets = Wallets::new().unwrap();
    for stated in [1, 70] {
        let intents = [&wallets.earn(&NATIVE, 50).unwrap(), &wallets.transfer_sol(stated).unwrap()];
        let plan = wallets.plan(&intents, vec![vec![wallets.pays(70)]]).unwrap();
        let chained = with_stated_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap();

        wallets.assert_refused(&chained, RegistryError::ChainInputInvalid);
    }
}

/// The source ensures no minimum, and the chain reads what it adds.
#[test]
fn a_source_without_a_minimum_feeds_a_chain() {
    let mut wallets = Wallets::new().unwrap();
    let to = lamports(&wallets.svm, &wallets.to);
    let intents = [&wallets.earn(&NATIVE, 0).unwrap(), &wallets.transfer_sol(50).unwrap()];
    let plan = wallets.plan(&intents, vec![vec![wallets.pays(70)]]).unwrap();

    wallets.send(&with_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap()).unwrap();

    assert_eq!(lamports(&wallets.svm, &wallets.to), to + 70);
}

/// `received` and `gained` measure one holding, so one of them is all that the inputs can read.
#[test]
fn an_output_is_spent_once() {
    for output in [measured::RECEIVED, measured::GAINED] {
        let mut wallets = Wallets::new().unwrap();
        let sink = wallets.transfer_sol(50).unwrap();
        let plan = wallets.plan(&[&wallets.earn(&NATIVE, 50).unwrap(), &sink, &sink], vec![vec![wallets.pays(70)]]);
        let once = with_chain(&plan.unwrap(), 1, &[AMOUNT_OF_FIRST]).unwrap();
        let twice = with_chain(&once, 2, &[reads(input::TRANSFER_AMOUNT, 0, output)]).unwrap();

        wallets.assert_refused(&twice, RegistryError::ChainSourceMissing);
    }
}

#[test]
fn a_chain_keeps_the_owner_and_the_mint() {
    let mut wallets = Wallets::new().unwrap();
    let of_another_owner = reads(input::TRANSFER_AMOUNT, 0, measured::GIVEN_AWAY);
    let sinks = [
        (wallets.transfer_sol(50), of_another_owner),
        (wallets.transfer("system.token.transfer", &wallets.payer, &NATIVE, 50), AMOUNT_OF_FIRST),
        (wallets.transfer("splToken.transfer", &wallets.owner, &wallets.token, 50), AMOUNT_OF_FIRST),
    ];

    for (sink, reference) in sinks {
        let gives_away = system_transfer(&wallets.payer.pubkey(), &wallets.to, 20);
        let intents = [&wallets.earn(&NATIVE, 50).unwrap(), &sink.unwrap()];
        let plan = wallets.plan(&intents, vec![vec![wallets.pays(70), gives_away]]).unwrap();

        wallets.assert_refused(&with_chain(&plan, 1, &[reference]).unwrap(), RegistryError::ChainSinkMismatch);
    }
}

#[test]
fn a_chained_input_limits_only_the_mint_of_its_source() {
    let mut wallets = Wallets::new().unwrap();
    let plan = |wallets: &Wallets, second: &Address| {
        let intents = [&wallets.earn(&NATIVE, 50).unwrap(), &wallets.spend(second, 60).unwrap()];
        wallets.plan(&intents, vec![vec![wallets.pays(70)]]).unwrap()
    };
    let amount = reads(input::SPEND_AMOUNT, 0, measured::RECEIVED);
    let note = reads(input::SPEND_NOTE, 0, measured::RECEIVED);

    let two_mints = with_chain(&plan(&wallets, &wallets.token), 1, &[amount]).unwrap();
    wallets.assert_refused(&two_mints, RegistryError::ChainSinkMismatch);
    let no_outflow = with_chain(&plan(&wallets, &NATIVE), 1, &[note]).unwrap();
    wallets.assert_refused(&no_outflow, RegistryError::ChainSinkMismatch);
    wallets.send(&with_chain(&plan(&wallets, &NATIVE), 1, &[amount]).unwrap()).unwrap();
}

/// The spender refuses an amount below 60. Its render passes, because no amount exists yet.
#[test]
fn execute_refuses_a_chain_below_a_minimum_of_its_spender() {
    for (gain, refused) in [(59, true), (60, false)] {
        let mut wallets = Wallets::new().unwrap();
        let intents = [&wallets.earn(&NATIVE, 0).unwrap(), &wallets.spend(&NATIVE, 60).unwrap()];
        let plan = wallets.plan(&intents, vec![vec![wallets.pays(gain)]]).unwrap();
        let chained = with_chain(&plan, 1, &[reads(input::SPEND_AMOUNT, 0, measured::RECEIVED)]).unwrap();

        match (wallets.send(&chained), refused) {
            (Ok(()), false) => {}
            (Err(failed), true) => assert!(failed_applies(&failed), "{failed}"),
            (sent, _) => panic!("a gain of {gain}: {sent:?}"),
        }
    }
}

/// The planner names the minimum before the person signs. The signed intent states zero.
#[test]
fn the_planner_refuses_a_chain_whose_estimate_is_below_a_minimum() {
    let wallets = Wallets::new().unwrap();
    let earn = wallets.earn(&NATIVE, 0).unwrap();
    let mut spend = wallets.spend(&NATIVE, 60).unwrap();
    spend.chained = vec![reads(input::SPEND_AMOUNT, 0, measured::RECEIVED)];
    spend.intent = with_zero(&spend.intent, &spend.chained).unwrap();
    let plan = |gain| {
        let answer = RemoteAnswer::instructions(vec![wallets.pays(gain)], Vec::new());
        prepare_answering(&wallets.svm, &[&earn, &spend], vec![answer])
    };

    let refused = plan(59).unwrap_err();
    let PlanError::ChainedBelowMinimum { input, estimate, minimum } = refused else { panic!("{refused}") };
    assert_eq!((input.as_str(), estimate, minimum), ("amount", 59, 60));

    let planned = plan(60).unwrap();
    assert_eq!(planned.intents[1].chained[0].estimate, 60);
    assert_eq!(planned.intents[1].intent, spend.intent);
}

#[test]
fn a_chain_reads_an_earlier_step_only() {
    let mut wallets = Wallets::new().unwrap();
    for step in [1, 2, 200] {
        let reference = reads(input::TRANSFER_AMOUNT, step, measured::RECEIVED);
        wallets.assert_transfer_refused(&[reference], RegistryError::ChainSourceMissing).unwrap();
    }

    let intents = [&wallets.transfer_sol(50).unwrap(), &wallets.earn(&NATIVE, 50).unwrap()];
    let plan = wallets.plan(&intents, vec![vec![wallets.pays(70)]]).unwrap();
    let later = with_chain(&plan, 0, &[reads(input::TRANSFER_AMOUNT, 1, measured::RECEIVED)]).unwrap();
    wallets.assert_refused(&later, RegistryError::ChainSourceMissing);
}

#[test]
fn the_references_of_a_step_are_in_order_and_name_an_amount() {
    let mut wallets = Wallets::new().unwrap();
    let recipient = reads(input::TRANSFER_TO, 0, measured::RECEIVED);

    for references in [&[][..], &[AMOUNT_OF_FIRST, AMOUNT_OF_FIRST], &[AMOUNT_OF_FIRST, recipient], &[recipient]] {
        wallets.assert_transfer_refused(references, RegistryError::ChainInputInvalid).unwrap();
    }
}

/// `note` takes the bytes of `amount`, so a write to `amount` would also change `note`.
#[test]
fn inputs_that_overlap_are_refused() {
    let mut wallets = Wallets::new().unwrap();
    let mut spend = wallets.spend(&NATIVE, 60).unwrap();
    let inputs = Intent::parse(&spend.intent).unwrap().intent_inputs().unwrap().to_vec();
    let stated = [input::SPEND_AMOUNT, input::SPEND_NOTE].map(|index| inputs[usize::from(index)]);
    let entries = bytemuck::cast_slice::<_, u8>(&stated);
    let position = spend.intent.windows(entries.len()).position(|bytes| bytes == entries).unwrap();
    let overlapped = [stated[0]; 2];
    spend.intent[position..][..entries.len()].copy_from_slice(bytemuck::cast_slice(&overlapped));
    let plan = wallets.plan(&[&wallets.earn(&NATIVE, 50).unwrap(), &spend], vec![vec![wallets.pays(70)]]).unwrap();

    let chained = with_chain(&plan, 1, &[reads(input::SPEND_AMOUNT, 0, measured::RECEIVED)]).unwrap();
    wallets.assert_refused(&chained, RegistryError::ChainInputInvalid);
}

/// Nothing can repeat a build of supplied instructions at the amount.
#[test]
fn supplied_instructions_refuse_a_chain() {
    let mut wallets = Wallets::new().unwrap();
    let sink = wallets.transfer("remote-transfer", &wallets.owner, &NATIVE, 50).unwrap();
    let sends = system_transfer(&wallets.owner.pubkey(), &wallets.to, 50);
    let intents = [&wallets.earn(&NATIVE, 50).unwrap(), &sink];
    let plan = wallets.plan(&intents, vec![vec![wallets.pays(70)], vec![sends]]).unwrap();

    wallets.assert_refused(&with_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap(), RegistryError::ChainNotAllowed);
}

fn token_instruction(accounts: &[(&Address, AccountRole)], data: Vec<u8>) -> Instruction {
    let account =
        |(address, role): &(&Address, AccountRole)| AccountMeta { address: spec_address(address), role: *role };

    Instruction { program: spec_address(&TOKEN_PROGRAM), accounts: accounts.iter().map(account).collect(), data }
}

fn token_transfer(from: &Address, to: &Address, owner: &Address, amount: u64) -> Instruction {
    let accounts = [(from, AccountRole::Writable), (to, AccountRole::Writable), (owner, AccountRole::ReadonlySigner)];

    token_instruction(&accounts, [&[3][..], &amount.to_le_bytes()].concat())
}

fn close_account(account: &Address, owner: &Address) -> Instruction {
    token_instruction(
        &[(account, AccountRole::Writable), (owner, AccountRole::Writable), (owner, AccountRole::ReadonlySigner)],
        vec![9],
    )
}
