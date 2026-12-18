//! The result account: in `execute`, the Squads builder writes its proposal into the PDA
//! `["result", rent payer]` that the registry tops up, and the registry reads it from there. Each
//! keypair proposal comes from the planner's `begin_intent` plan, as one `execute` step with the
//! same arguments and accounts.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::Signer;
use intents_planner::{AccountMeta, Instruction, Plan};
use intents_spec::builder::{Built, RESULT_ACCOUNT_LEN, RESULT_SEED};
use intents_spec::invocation::execute_args::{AccountCount, ExecuteArgsWriter, StepView};
use intents_spec::invocation::verify_args::VerifyArgsView;
use intents_spec::AccountRole;
use intents_squads::{INITIATE, VOTE};
use registry::RegistryError;

use crate::client::system_program;
use crate::intents::spec_address;
use crate::squads::token2022::{token2022_setup, Extensions, Token2022, TokenSend};
use crate::squads::{keypair_setup, proposal_status, propose_plan, ProposalOptions, Setup, ACTIVE, NEXT_INDEX};
use crate::svm::{failure, lamports, send_plan, Failure};

/// `begin_intent`'s accounts before the remaining ones, and its payers and documents among them.
const BEGIN_FIXED_ACCOUNTS: usize = 9;
const BEGIN_FEE_PAYER: usize = 1;
const BEGIN_RENT_PAYER: usize = 2;
const BEGIN_DOCUMENTS: core::ops::Range<usize> = 3..7;
const MAX_RETURN_DATA: usize = 1_024;

/// The remaining accounts of `execute`, each address once with the union of its roles.
#[derive(Default)]
struct BundleAccounts(Vec<AccountMeta>);

impl BundleAccounts {
    fn position(&mut self, meta: &AccountMeta) -> Result<u8, Failure> {
        let found = self.0.iter().position(|named| named.address == meta.address).unwrap_or(self.0.len());

        if found == self.0.len() {
            self.0.push(AccountMeta { address: meta.address, role: AccountRole::Readonly });
        }

        if let Some(named) = self.0.get_mut(found) {
            named.role = named.role.union(meta.role);
        }

        u8::try_from(found).map_err(|error| failure(error.to_string()))
    }
}

fn result_address(rent_payer: &Address) -> Address {
    Address::find_program_address(&[RESULT_SEED, rent_payer.as_ref()], &squads_builder::ID).0
}

fn begin_intent(plan: &Plan) -> Result<&Instruction, Failure> {
    let verify = plan.intents.first().and_then(|intent| intent.verify);

    verify.and_then(|at| plan.transaction.instructions.get(at)).ok_or_else(|| failure("no begin_intent".into()))
}

fn begin_args(begin: &Instruction) -> Result<VerifyArgsView<'_>, Failure> {
    VerifyArgsView::parse(&begin.data).map_err(|error| failure(format!("{error:?}")))
}

fn planned_rent_cap(plan: &Plan) -> Result<u64, Failure> {
    Ok(begin_args(begin_intent(plan)?)?.layout.rent_cap_lamports())
}

/// The plan's `begin_intent` as one `execute` step with the same arguments, and the result account
/// writable. The step names the documents, the implementation's table and the nested accounts. The
/// guarded accounts and the built instructions' accounts join the remaining accounts.
fn execute_of(plan: &Plan, rent_cap: u64) -> Result<Plan, Failure> {
    let missing = |what: &str| failure(format!("the plan holds no {what}"));
    let begin = begin_intent(plan)?;
    let args = begin_args(begin)?;
    let payer = |at: usize| begin.accounts.get(at).map(|meta| meta.address).ok_or_else(|| missing("payer"));
    let [fee_payer, rent_payer] = [payer(BEGIN_FEE_PAYER)?, payer(BEGIN_RENT_PAYER)?];

    let documents = begin.accounts.get(BEGIN_DOCUMENTS).ok_or_else(|| missing("documents"))?;
    let tail = begin.accounts.get(BEGIN_FIXED_ACCOUNTS..).ok_or_else(|| missing("tail"))?;
    let nested_len = args.nested.accounts().map_err(|error| failure(format!("{error:?}")))?;
    let own_len = tail.len().checked_sub(nested_len).ok_or_else(|| missing("own accounts"))?;
    let chain_len = own_len.checked_sub(args.layout.guarded().count()).ok_or_else(|| missing("chain"))?;
    let chain = tail.get(..chain_len).ok_or_else(|| missing("chain"))?;
    let nested = tail.get(own_len..).ok_or_else(|| missing("nested accounts"))?;
    let intent = plan.intents.first().ok_or_else(|| missing("intent"))?;
    let built = plan.transaction.instructions.get(intent.span.clone()).ok_or_else(|| missing("built span"))?;

    let result = spec_address(&result_address(&Address::new_from_array(rent_payer.0)));
    let mut accounts = BundleAccounts::default();
    accounts.position(&AccountMeta { address: result, role: AccountRole::Writable })?;
    let positions = documents.iter().chain(chain).chain(nested).map(|meta| accounts.position(meta));
    let positions = positions.collect::<Result<Vec<u8>, _>>()?;
    let built_accounts = built.iter().flat_map(|instruction| {
        let program = AccountMeta { address: instruction.program, role: AccountRole::Readonly };

        instruction.accounts.iter().copied().chain([program])
    });

    built_accounts.chain(tail.iter().copied()).try_for_each(|meta| accounts.position(&meta).map(drop))?;

    let step = StepView {
        intent: args.intent,
        outputs: args.outputs,
        bumps: args.bumps,
        builder_bumps: args.builder_bumps,
        rent_cap,
        accounts: &positions,
        chain_len: AccountCount::of_len(chain_len).ok_or_else(|| missing("short chain"))?,
        supplied: &[],
        nested: args.nested.bytes,
    };

    execute_plan([fee_payer, rent_payer], step, accounts.0)
}

/// `execute` of one step, with the fee payer and the rent payer of `payers`.
fn execute_plan(
    payers: [intents_spec::Address; 2],
    step: StepView<'_>,
    remaining: Vec<AccountMeta>,
) -> Result<Plan, Failure> {
    let writer = ExecuteArgsWriter {
        steps: vec![step],
        expires_at: u64::MAX,
        issued_at: 0,
        principal: None,
        relay_fee: None,
        guards: Vec::new(),
        labels: None,
    };
    let data = writer.instruction_data().map_err(|error| failure(format!("{error:?}")))?;
    let [fee_payer, rent_payer] = payers;
    let fixed = [
        AccountMeta { address: fee_payer, role: AccountRole::WritableSigner },
        AccountMeta { address: rent_payer, role: AccountRole::Readonly },
        AccountMeta { address: spec_address(&system_program()), role: AccountRole::Readonly },
    ];
    let accounts = fixed.into_iter().chain(remaining).collect();
    let execute = Instruction { program: spec_address(&registry::ID), accounts, data };
    let budget = intents_planner::Budget { heap_size: 256 * 1024, ..intents_planner::Budget::MAXIMUM };
    let transaction =
        intents_planner::Transaction { fee_payer, instructions: vec![execute], budget, priority_fee_lamports: 0 };

    Ok(Plan {
        message: String::new(),
        intents: Vec::new(),
        transaction,
        signatures: Vec::new(),
        units_consumed: 0,
        units_by_instruction: Vec::new(),
        frozen: None,
    })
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
    let plan = TokenSend::token_2022(token.mint).propose(&token.setup, &token.member.pubkey(), options)?;

    execute_of(&plan, u64::MAX)
}

/// The keypair member's proposal of a SOL transfer through `execute`.
fn transfer_proposal(setup: &Setup, member: &Address, rent_cap: u64) -> Result<Plan, Failure> {
    execute_of(&propose_plan(setup, member)?, rent_cap)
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

    setup.svm.set_account(result_address(&member.pubkey()), foreign).unwrap();
    let plan = transfer_proposal(&setup, &member.pubkey(), u64::MAX).unwrap();

    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();

    assert!(failed.is(RegistryError::WrongResultAccount), "{failed}");
    assert_eq!(proposal_status(&setup, NEXT_INDEX), None);
}

/// The planner's cap covers the proposal's own accounts. The step needs the top-up on top of it.
#[test]
fn the_top_up_counts_against_the_step_rent_cap() {
    let (mut setup, member) = keypair_setup(INITIATE | VOTE).unwrap();
    let planned = planned_rent_cap(&propose_plan(&setup, &member.pubkey()).unwrap()).unwrap();
    let plan = transfer_proposal(&setup, &member.pubkey(), planned).unwrap();
    let failed = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::RentCapExceeded), "{failed}");

    let plan = transfer_proposal(&setup, &member.pubkey(), planned + result_rent(&setup.svm)).unwrap();
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();

    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
}
