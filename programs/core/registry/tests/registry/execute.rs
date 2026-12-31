//! `execute` as a client builds it by hand: each step names its accounts by their positions in one
//! account list. The registry builds each step and runs it by CPI under its postconditions.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{AccountMeta, IndexedInstructionsWriter, Instruction, Plan};
use intents_program_testing::{definitions, prepare, Documents};
use intents_spec::AccountRole;
use registry::RegistryError;

use crate::client::system_program;
use crate::intents::{implementation_accounts, publish_intent, spec_address, system_transfer, Published};
use crate::svm::{failure, funded, send_plan, svm, units_consumed, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};
use crate::vector::own_scope;

/// One step as the test states it: its documents, the instructions that its recipe builds, and
/// whether the step supplies them.
pub struct TestStep {
    /// The interface index, the implementation index, then the two versions.
    pub fixed: [Address; 4],
    pub documents: Documents,
    pub built: Vec<Instruction>,
    pub extra_accounts: Vec<intents_spec::Address>,
    pub rent_cap: u64,
    pub supplied: bool,
    /// Accounts that only the text reads, such as the publisher's organization.
    pub message_accounts: Vec<intents_spec::Address>,
    /// The builder's program data, which ends the step's accounts.
    pub program_data: Vec<intents_spec::Address>,
}

/// The step's own accounts: the implementation's table, the builder's last round, then every
/// other address that a built instruction names.
struct OwnAccounts {
    addresses: Vec<intents_spec::Address>,
    supplied: Vec<u8>,
    builder_stated: Vec<u8>,
    positions: Vec<u8>,
    program_data: u8,
}

impl TestStep {
    fn own(&self, svm: &LiteSVM) -> Result<OwnAccounts, Failure> {
        let table = implementation_accounts(svm, &self.documents)?;
        let first = table.addresses.iter().map(spec_address).chain(self.extra_accounts.iter().copied()).collect();
        let writer =
            IndexedInstructionsWriter::new(first, self.built.iter()).map_err(|error| failure(error.to_string()))?;
        let supplied = if self.supplied { writer.bytes } else { Vec::new() };
        let unnamed = self.message_accounts.iter().filter(|address| !writer.addresses.contains(address));
        let addresses = writer.addresses.iter().chain(unnamed).copied().collect();

        let program_data = u8::try_from(self.program_data.len()).map_err(|error| failure(error.to_string()))?;

        Ok(OwnAccounts {
            addresses,
            supplied,
            builder_stated: table.builder_stated,
            positions: Vec::new(),
            program_data,
        })
    }

    fn chain_len(&self, svm: &LiteSVM) -> Result<u8, Failure> {
        let table = implementation_accounts(svm, &self.documents)?.addresses.len();

        let len = table.checked_add(self.extra_accounts.len()).ok_or_else(|| failure("too many accounts".into()))?;

        u8::try_from(len).map_err(|error| failure(error.to_string()))
    }
}

/// The remaining accounts of a registry call, each address once with the union of its roles.
#[derive(Default)]
pub struct BundleAccounts(pub Vec<AccountMeta>);

/// A step whose accounts are positions in a [`BundleAccounts`].
pub struct PositionedStep {
    own: OwnAccounts,
    intent: Vec<u8>,
    chain_len: u8,
    rent_cap: u64,
}

impl PositionedStep {
    pub fn args(&self) -> registry::StepArgs<'_> {
        registry::StepArgs {
            intent: &self.intent,
            outputs: &[],
            builder_stated: &self.own.builder_stated,
            rent_cap: self.rent_cap,
            accounts: &self.own.positions,
            chain_len: registry::intent_args::AccountCount::new(self.chain_len),
            supplied: &self.own.supplied,
            nested_calls: &[],
            builder_program_data: registry::intent_args::AccountCount::new(self.own.program_data),
            chained: None,
        }
    }
}

impl BundleAccounts {
    pub fn positioned(&mut self, svm: &LiteSVM, step: &TestStep) -> Result<PositionedStep, Failure> {
        let mut own = step.own(svm)?;
        self.step(svm, step, &mut own).map(drop)?;

        Ok(PositionedStep {
            own,
            intent: step.documents.intent.clone(),
            chain_len: step.chain_len(svm)?,
            rent_cap: step.rent_cap,
        })
    }

    pub fn position(&mut self, address: intents_spec::Address, role: AccountRole) -> Result<u8, Failure> {
        let found = self.0.iter().position(|meta| meta.address == address).unwrap_or(self.0.len());

        if found == self.0.len() {
            self.0.push(AccountMeta { address, role: AccountRole::Readonly });
        }

        if let Some(meta) = self.0.get_mut(found) {
            meta.role = meta.role.union(role);
        }

        u8::try_from(found).map_err(|error| failure(error.to_string()))
    }

    /// The step's arguments, with each of its accounts as a position here.
    fn step<'s>(
        &mut self,
        svm: &LiteSVM,
        step: &'s TestStep,
        own: &'s mut OwnAccounts,
    ) -> Result<registry::StepArgs<'s>, Failure> {
        let documents = step.fixed.iter().map(|address| (spec_address(address), AccountRole::Readonly));
        let named = own.addresses.iter().map(|address| (*address, built_role(&step.built, address)));
        let program_data = step.program_data.iter().map(|address| (*address, AccountRole::Readonly));
        own.positions = documents
            .chain(named)
            .chain(program_data)
            .map(|(address, role)| self.position(address, role))
            .collect::<Result<_, _>>()?;

        Ok(registry::StepArgs {
            intent: &step.documents.intent,
            outputs: &[],
            builder_stated: &own.builder_stated,
            rent_cap: step.rent_cap,
            accounts: &own.positions,
            chain_len: registry::intent_args::AccountCount::new(step.chain_len(svm)?),
            supplied: &own.supplied,
            nested_calls: &[],
            builder_program_data: registry::intent_args::AccountCount::new(own.program_data),
            chained: None,
        })
    }
}

/// What a bundle states besides its steps and the scope accounts of its principals.
#[derive(Clone, Default)]
pub struct BundleTerms {
    pub principal: Option<Address>,
    pub relay_fee: Option<u64>,
    pub guards: Vec<TestGuard>,
    /// Accounts that no step names, such as a followed scope, or a guard's program, config and
    /// executor PDA.
    pub accounts: Vec<AccountMeta>,
    pub issued_at: u64,
    /// `u64::MAX` when none.
    pub expires_at: Option<u64>,
    /// The label book that the label hints name, with no hinted entry.
    pub book: Option<Address>,
}

/// One guard entry of a bundle: the counter, which the hooks write, and the tail.
#[derive(Clone)]
pub struct TestGuard {
    pub counter: Address,
    pub tail: Vec<Address>,
}

/// `execute` of `steps` paid by `fee_payer`, with the scope account of each of `principals`.
pub fn execute_plan(
    svm: &LiteSVM,
    fee_payer: &Address,
    steps: &[TestStep],
    principals: &[Address],
) -> Result<Plan, Failure> {
    execute_bundle(svm, fee_payer, steps, principals, &BundleTerms::default())
}

/// `execute_plan` with `terms`. The principal signs, and is writable when it pays a relay fee.
pub fn execute_bundle(
    svm: &LiteSVM,
    fee_payer: &Address,
    steps: &[TestStep],
    principals: &[Address],
    terms: &BundleTerms,
) -> Result<Plan, Failure> {
    let mut accounts = BundleAccounts::default();
    let own_scope = |principal: &Address| {
        intents_registry_client::own_scope_address(&spec_address(principal)).map_err(|error| failure(error.to_string()))
    };
    terms
        .principal
        .iter()
        .try_for_each(|principal| accounts.position(own_scope(principal)?, AccountRole::Readonly).map(drop))?;

    let mut owns = steps.iter().map(|step| step.own(svm)).collect::<Result<Vec<_>, _>>()?;
    let step_args =
        steps.iter().zip(&mut owns).map(|(step, own)| accounts.step(svm, step, own)).collect::<Result<_, _>>()?;

    for principal in principals {
        accounts.position(own_scope(principal)?, AccountRole::Readonly)?;
    }

    terms.accounts.iter().try_for_each(|meta| accounts.position(meta.address, meta.role).map(drop))?;
    terms.book.iter().try_for_each(|book| accounts.position(spec_address(book), AccountRole::Readonly).map(drop))?;
    let principal_role = match terms.relay_fee {
        Some(_) => AccountRole::WritableSigner,
        None => AccountRole::ReadonlySigner,
    };
    let principal = terms.principal.map(|key| accounts.position(spec_address(&key), principal_role)).transpose()?;
    let guards = terms
        .guards
        .iter()
        .map(|guard| {
            let counter = accounts.position(spec_address(&guard.counter), AccountRole::Writable)?;
            let tail = guard.tail.iter().map(|address| accounts.position(spec_address(address), AccountRole::Readonly));

            Ok((counter, tail.collect::<Result<Vec<_>, Failure>>()?))
        })
        .collect::<Result<Vec<_>, Failure>>()?;

    let args = registry::ExecuteArgs {
        steps: step_args,
        expires_at: terms.expires_at.unwrap_or(u64::MAX),
        issued_at: terms.issued_at,
        principal: principal.map(registry::intent_args::AccountSlot::new),
        relay_fee: terms.relay_fee,
        guards: guards
            .iter()
            .map(|(counter, tail)| registry::GuardArgs {
                counter: registry::intent_args::AccountSlot::new(*counter),
                tail,
            })
            .collect(),
        book: terms.book,
    };
    let data = anchor_lang::InstructionData::data(&registry::instruction::Execute { args });
    let fee_payer = spec_address(fee_payer);
    let fixed = [
        AccountMeta { address: fee_payer, role: AccountRole::WritableSigner },
        AccountMeta { address: fee_payer, role: AccountRole::Readonly },
        AccountMeta { address: spec_address(&system_program()), role: AccountRole::Readonly },
    ];
    let accounts = fixed.into_iter().chain(accounts.0).collect();

    Ok(single_plan(fee_payer, Instruction { program: spec_address(&registry::ID), accounts, data }))
}

/// A plan of one registry instruction, with the highest limits in the default heap frame.
pub fn single_plan(fee_payer: intents_spec::Address, instruction: Instruction) -> Plan {
    let budget = intents_planner::Budget::UNMEASURED;
    let transaction =
        intents_planner::Transaction { fee_payer, instructions: vec![instruction], budget, priority_fee_lamports: 0 };

    Plan {
        message: String::new(),
        intents: Vec::new(),
        transaction,
        signatures: Vec::new(),
        units_consumed: 0,
        units_by_instruction: Vec::new(),
        frozen: None,
    }
}

/// The union of the roles that the built instructions give `address`.
fn built_role(built: &[Instruction], address: &intents_spec::Address) -> AccountRole {
    built
        .iter()
        .flat_map(|instruction| &instruction.accounts)
        .filter(|meta| meta.address == *address)
        .fold(AccountRole::Readonly, |role, meta| role.union(meta.role))
}

pub(crate) const TEST_BUILDER_TRANSFER: &str =
    include_str!("../../../../testing/test-builder/fixtures/test-builder-transfer.json");

pub struct Transfer {
    pub svm: LiteSVM,
    pub published: Published,
    pub fee_payer: Keypair,
    pub from: Keypair,
    pub to: Keypair,
}

impl Transfer {
    pub fn new(implementation: &'static str) -> Result<Self, Failure> {
        Self::of(definitions::TOKEN_TRANSFER, implementation)
    }

    pub fn of(interface: &'static str, implementation: &'static str) -> Result<Self, Failure> {
        let mut svm = svm()?;
        let published = publish_intent(&mut svm, interface, implementation, true)?;
        let fee_payer = funded(&mut svm, SOL)?;
        let from = funded(&mut svm, 10 * SOL)?;

        Ok(Self { svm, published, fee_payer, from, to: crate::svm::keypair() })
    }

    pub fn intent(&self, implementation: &str, mint: &Address, amount: u64) -> String {
        self.intent_to(implementation, mint, amount, &self.to.pubkey())
    }

    pub fn intent_to(&self, implementation: &str, mint: &Address, amount: u64, to: &Address) -> String {
        format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/token.transfer@^1",
                 "implementation": "solana.org/{implementation}@^1",
                 "inputs": {{ "from": "{}", "to": "{to}", "mint": "{mint}", "amount": "{amount}" }} }}"#,
            self.from.pubkey(),
        )
    }

    /// The step of the intent, with the instructions of its built-only plan.
    pub fn step(&self, implementation: &str, mint: &Address, amount: u64) -> Result<TestStep, Failure> {
        self.step_to(implementation, mint, amount, &self.to.pubkey())
    }

    pub fn step_to(
        &self,
        implementation: &str,
        mint: &Address,
        amount: u64,
        to: &Address,
    ) -> Result<TestStep, Failure> {
        let text = self.intent_to(implementation, mint, amount, to);
        let planned = self.published.compile(&text, &self.fee_payer.pubkey())?.built_only();
        let plan = prepare(&self.svm, &planned).map_err(|error| failure(error.to_string()))?;

        self.supplied_step(&text, plan.transaction.instructions, false)
    }

    pub fn supplied_step(&self, text: &str, built: Vec<Instruction>, supplied: bool) -> Result<TestStep, Failure> {
        let documents = self.published.compile(text, &self.fee_payer.pubkey())?;
        let accounts = &self.published.accounts;

        Ok(TestStep {
            fixed: [
                accounts.interface_index,
                accounts.implementation_index,
                accounts.interface_version,
                accounts.implementation_version,
            ],
            documents,
            built,
            extra_accounts: Vec::new(),
            rent_cap: u64::MAX,
            supplied,
            message_accounts: Vec::new(),
            program_data: Vec::new(),
        })
    }

    pub fn bundle(&self, steps: &[TestStep]) -> Result<Plan, Failure> {
        execute_plan(&self.svm, &self.fee_payer.pubkey(), steps, &[self.from.pubkey()])
    }

    pub fn bundle_with(&self, steps: &[TestStep], terms: &BundleTerms) -> Result<Plan, Failure> {
        execute_bundle(&self.svm, &self.fee_payer.pubkey(), steps, &[self.from.pubkey()], terms)
    }

    pub fn send(&mut self, plan: &Plan) -> Result<(), Failure> {
        send_plan(&mut self.svm, plan, &[&self.fee_payer, &self.from]).map(|_| ())
    }
}

/// The implementation's address table holds the System program, and its `invokesOnly` does not. The
/// planner refuses the plan, so the step states the transfer itself.
#[test]
fn execute_refuses_a_static_call_that_invokes_only_does_not_list() {
    let memo_only = definitions::SYSTEM_TRANSFER.replace(
        r#""postConditions": ["#,
        r#""postConditions": [{ "invokesOnly": ["MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr"] },"#,
    );
    let mut setup = Transfer::new(Box::leak(memo_only.into_boxed_str())).unwrap();
    let text = setup.intent("system.token.transfer", &system_program(), SOL);
    let transfer = crate::intents::system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let step = setup.supplied_step(&text, vec![transfer], false).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::ProgramNotListed), "{failed}");
}

#[test]
fn execute_runs_a_static_transfer() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), 2 * SOL).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();

    let sent = send_plan(&mut setup.svm, &bundle, &[&setup.fee_payer, &setup.from]).unwrap();
    let units = units_consumed(&sent.logs, &registry::ID).unwrap();
    println!("execute, system.token.transfer: {units} CU");

    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(2 * SOL));
}

/// The transfer writes the destination token account, which the step's table holds. The CPI fails
/// if a borrow of the table outlives the checks.
#[test]
fn execute_releases_every_borrow_before_the_calls() {
    let mut setup = Transfer::new(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let mint = Keypair::new().pubkey();
    let source = associated_token_account(&setup.from.pubkey(), &mint);
    let destination = associated_token_account(&setup.to.pubkey(), &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &setup.from.pubkey(), 500_000_000).unwrap();
    set_token_account(&mut setup.svm, &destination, &mint, &setup.to.pubkey(), 0).unwrap();
    let step = setup.step("splToken.transfer", &mint, 100_000_000).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();

    setup.send(&bundle).unwrap();

    assert_eq!(token_amount(&setup.svm, &destination), Some(100_000_000));
}

/// Each step snapshots and evaluates its own guards. Together the two steps send more than either
/// transfer's bound, so a guard of one step that saw the other's transfer would fail.
#[test]
fn each_step_evaluates_only_its_own_guards() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let first = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let second = setup.step("system.token.transfer", &system_program(), 2 * SOL).unwrap();
    let bundle = setup.bundle(&[first, second]).unwrap();

    setup.send(&bundle).unwrap();

    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(3 * SOL));
}

/// The rent that a step spends is bounded by its rent cap.
#[test]
fn a_step_that_spends_more_rent_than_its_cap_fails() {
    let mut setup = Transfer::new(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let mint = Keypair::new().pubkey();
    let source = associated_token_account(&setup.from.pubkey(), &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &setup.from.pubkey(), 500_000_000).unwrap();
    let step = setup.step("splToken.transfer", &mint, 100_000_000).unwrap();
    let capped = TestStep { rent_cap: 0, ..step };
    let bundle = setup.bundle(&[capped]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::PostconditionFailed), "{failed}");
}

/// Each principal's own scope account must be among the accounts, even when it holds no scope.
#[test]
fn a_step_without_its_principals_scope_account_fails() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = execute_plan(&setup.svm, &setup.fee_payer.pubkey(), &[step], &[]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::ScopeMissing), "{failed}");
}

/// A transfer from `setup.from` as the declared principal, with `own_scope` in the place of its own
/// scope. The plan names the own scope only there.
fn with_own_scope(setup: &Transfer, own_scope: &Address) -> Result<Plan, Failure> {
    let step = setup.step("system.token.transfer", &system_program(), SOL)?;
    let terms = BundleTerms { principal: Some(setup.from.pubkey()), ..BundleTerms::default() };
    let mut plan = setup.bundle_with(&[step], &terms)?;
    let calls = plan.transaction.instructions.iter_mut();
    let execute = calls.into_iter().find(|call| call.data.starts_with(&intents_spec::EXECUTE));
    let first_remaining = execute.and_then(|execute| execute.accounts.get_mut(3));
    let first_remaining = first_remaining.ok_or_else(|| failure("no remaining account".into()))?;
    assert_eq!(first_remaining.address, spec_address(&own_scope::address(&setup.from.pubkey())));
    first_remaining.address = spec_address(own_scope);

    Ok(plan)
}

/// The scope of kind `Own` at the principal's own scope PDA binds it, and no other account stands
/// in for it: another wallet's own scope, the principal's indexed scope 0, a followed scope, the
/// same bytes in an account of another program, or an empty account off the PDA.
#[test]
fn only_the_principals_own_scope_binds_it() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
    let empty = Keypair::new().pubkey();
    let missing = setup.send(&with_own_scope(&setup, &empty).unwrap()).unwrap_err();
    assert!(missing.is(RegistryError::ScopeMissing), "{missing}");

    let other = funded(&mut setup.svm, SOL).unwrap().pubkey();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &other).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    crate::follows::follow(&mut setup.svm, &setup.from.pubkey(), &own_scope::address(&other));
    let indexed = create_indexed_scope(&mut setup.svm, &setup.from).unwrap();

    for stand_in in [own_scope::address(&other), indexed, empty] {
        let failed = setup.send(&with_own_scope(&setup, &stand_in).unwrap()).unwrap_err();
        assert!(failed.is(RegistryError::ScopeMissing), "{stand_in}: {failed}");
    }

    let mut copied = setup.svm.get_account(&own_scope::address(&setup.from.pubkey())).unwrap();
    copied.owner = Keypair::new().pubkey();
    let copy = Keypair::new().pubkey();
    setup.svm.set_account(copy, copied).unwrap();
    let foreign = setup.send(&with_own_scope(&setup, &copy).unwrap()).unwrap_err();
    assert!(foreign.error.contains("IllegalOwner"), "{foreign}");

    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let followed = AccountMeta { address: spec_address(&own_scope::address(&other)), role: AccountRole::Readonly };
    let terms =
        BundleTerms { principal: Some(setup.from.pubkey()), accounts: vec![followed], ..BundleTerms::default() };
    setup.send(&setup.bundle_with(&[step], &terms).unwrap()).unwrap();
}

/// Creates the indexed scope 0 of `creator`, with `creator` as its authority.
fn create_indexed_scope(svm: &mut LiteSVM, creator: &Keypair) -> Result<Address, Failure> {
    use anchor_lang::solana_program::instruction::{AccountMeta as Meta, Instruction as Call};
    use intents_spec::registry::scope::{ScopeLock, SCOPE_SEED};

    let creator_address = creator.pubkey();
    let seeds = [SCOPE_SEED, creator_address.as_ref(), &[0, 0]];
    let scope = Address::find_program_address(&seeds, &registry::ID).0;
    let args = registry::CreateScopeArgs {
        index: 0,
        authority: creator.pubkey(),
        lock: u8::from(ScopeLock::Editable),
        maximum_age: 300,
        entries: Vec::new(),
    };
    let accounts =
        vec![Meta::new(creator.pubkey(), true), Meta::new(scope, false), Meta::new_readonly(system_program(), false)];
    let data = anchor_lang::InstructionData::data(&registry::instruction::ScopeCreate { args });
    crate::svm::send(svm, &[Call { program_id: registry::ID, accounts, data }], &[creator])?;

    let stored = svm.get_account(&scope).ok_or_else(|| failure("no indexed scope".into()))?;
    let kind = intents_spec::registry::scope::Scope::parse(&stored.data).map(|scope| scope.header.kind());
    assert_eq!(kind, Ok(Ok(intents_spec::registry::scope::ScopeKind::Indexed)));

    Ok(scope)
}

#[test]
fn a_bundle_with_no_step_or_a_position_past_the_accounts_fails() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let empty = execute_plan(&setup.svm, &setup.fee_payer.pubkey(), &[], &[]).unwrap();
    let failed = send_plan(&mut setup.svm, &empty, &[&setup.fee_payer]).unwrap_err();
    assert!(failed.is(RegistryError::NoSteps), "{failed}");

    let mut bundle = setup.bundle(&[step]).unwrap();
    let execute = &mut bundle.transaction.instructions[0];
    execute.accounts.truncate(4);
    let failed = send_plan(&mut setup.svm, &bundle, &[&setup.fee_payer]).unwrap_err();

    assert!(failed.is(RegistryError::WrongStepAccounts), "{failed}");
}

/// A static step supplies no instructions: the registry builds them.
#[test]
fn a_static_step_refuses_supplied_instructions() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle(&[TestStep { supplied: true, ..step }]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::WrongRecipeKind), "{failed}");
}

/// The narrow that the scope's authority signs with no change, which makes the scope bind.
pub fn enforce(svm: &mut LiteSVM, authority: &Keypair) -> Result<(), Failure> {
    let narrow = registry::ScopeUpdate::Narrow(registry::NarrowScopeArgs { remove: Vec::new(), replace: Vec::new() });

    change_own_scope(svm, authority, narrow, &[])
}

/// Sends `update` to the own scope of `authority`, with `remaining` as its readonly remaining accounts.
pub fn change_own_scope(
    svm: &mut LiteSVM,
    authority: &Keypair,
    update: registry::ScopeUpdate,
    remaining: &[Address],
) -> Result<(), Failure> {
    let update = own_scope_update(&authority.pubkey(), update, remaining);

    crate::svm::send(svm, &[update], &[authority]).map(drop)
}

pub fn own_scope_update(
    authority: &Address,
    update: registry::ScopeUpdate,
    remaining: &[Address],
) -> anchor_lang::solana_program::instruction::Instruction {
    use anchor_lang::solana_program::instruction::AccountMeta as Meta;

    let scope = own_scope::address(authority);
    let accounts = [
        Meta::new(scope, false),
        Meta::new(*authority, true),
        Meta::new_readonly(system_program(), false),
        Meta::new(own_scope::pending(&scope), false),
    ];
    let remaining = remaining.iter().map(|address| Meta::new_readonly(*address, false));

    anchor_lang::solana_program::instruction::Instruction {
        program_id: registry::ID,
        accounts: accounts.into_iter().chain(remaining).collect(),
        data: anchor_lang::InstructionData::data(&registry::instruction::UpdateScope { update }),
    }
}

/// A scope that a stranger creates binds nothing. Once its authority signs a change, it binds, and
/// the transfer is outside its entries.
#[test]
fn a_scope_binds_only_after_its_authority_signs_a_change() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    own_scope::set_defaults(&mut setup.svm, &["org:chewing.glass"]).unwrap();
    let stranger = funded(&mut setup.svm, SOL).unwrap();
    own_scope::create(&mut setup.svm, &stranger, &setup.from.pubkey()).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();

    setup.send(&bundle).unwrap();

    enforce(&mut setup.svm, &setup.from).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();
    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
}

/// A remote step supplies its instructions. They run under the postconditions, so a larger amount
/// fails.
#[test]
fn a_remote_step_runs_its_supplied_instructions_under_the_postconditions() {
    let mut setup = Transfer::new(crate::verify_remote::IMPLEMENTATION).unwrap();
    let text = setup.intent("remote-transfer", &system_program(), SOL);
    let larger = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), 2 * SOL);
    let bundle = setup.bundle(&[setup.supplied_step(&text, vec![larger], true).unwrap()]).unwrap();
    let failed = setup.send(&bundle).unwrap_err();
    assert!(failed.is(RegistryError::PostconditionFailed), "{failed}");

    let honest = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let bundle = setup.bundle(&[setup.supplied_step(&text, vec![honest], true).unwrap()]).unwrap();
    setup.send(&bundle).unwrap();

    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(SOL));
}

/// A built signer must be a signer input or a payer. The recipient signs the
/// transaction, and the intent does not name it as a signer.
#[test]
fn a_step_refuses_a_built_signer_that_is_no_signer_input() {
    let mut setup = Transfer::new(crate::verify_remote::IMPLEMENTATION).unwrap();
    setup.svm.airdrop(&setup.to.pubkey(), SOL).unwrap();
    let text = setup.intent("remote-transfer", &system_program(), SOL);
    let honest = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let back = system_transfer(&setup.to.pubkey(), &setup.from.pubkey(), 1);
    let bundle = setup.bundle(&[setup.supplied_step(&text, vec![honest, back], true).unwrap()]).unwrap();

    let failed = send_plan(&mut setup.svm, &bundle, &[&setup.fee_payer, &setup.from, &setup.to]).unwrap_err();

    assert!(failed.is(RegistryError::UnexpectedSigner), "{failed}");
}

/// A program step calls the builder by CPI and runs what it returns.
#[test]
fn a_program_step_runs_what_its_builder_returns() {
    let mut setup = Transfer::new(TEST_BUILDER_TRANSFER).unwrap();
    let step = setup.step("test-builder-transfer", &system_program(), 2 * SOL).unwrap();
    let step = TestStep { extra_accounts: vec![spec_address(&test_builder::EXTRA_ACCOUNT)], ..step };
    let bundle = setup.bundle(&[step]).unwrap();

    setup.send(&bundle).unwrap();

    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(2 * SOL));
}
