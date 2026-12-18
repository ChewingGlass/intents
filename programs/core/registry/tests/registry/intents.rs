//! `token.transfer` and one implementation of it in the registry, and `begin_intent` as a client
//! builds it by hand. The tests change that instruction, and compare the planner's with it.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use intents_compiler::Catalog;
use intents_engine::{Payers, Recipe, Resolution};
use intents_planner::{AccountMap, AccountMeta, Instruction, Plan, Transaction};
use intents_program_testing::{definitions, fetch, Documents};
use intents_spec::invocation::execute_args::{ExecuteArgsView, ExecuteArgsWriter, StepView};
use intents_spec::AccountRole;

use registry::SegmentLayout;

use crate::fixture::{DocumentTarget, Organization};
use crate::svm::{failure, Failure};
use intents_spec::wire::DocumentKind;

const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass");

/// The accounts of `begin_intent` before the implementation's.
pub struct VerifyAccounts {
    pub interface_index: Address,
    pub implementation_index: Address,
    pub interface_version: Address,
    pub implementation_version: Address,
}

pub struct Published {
    pub organization: Organization,
    pub accounts: VerifyAccounts,
    pub interface: &'static str,
    pub implementation: &'static str,
}

/// Publishes `token.transfer` and `implementation` under `chewing.glass`. The implementation is
/// approved when `approve` is set.
pub fn publish_transfer(svm: &mut LiteSVM, implementation: &'static str, approve: bool) -> Result<Published, Failure> {
    publish_intent(svm, definitions::TOKEN_TRANSFER, implementation, approve)
}

pub fn publish_intent(
    svm: &mut LiteSVM,
    interface: &'static str,
    implementation: &'static str,
    approve: bool,
) -> Result<Published, Failure> {
    let organization = Organization::create(svm, "chewing.glass")?;

    publish_pair(svm, organization, interface, implementation, approve)
}

/// Publishes `interface` and `implementation` under an organization that already exists.
pub fn publish_pair(
    svm: &mut LiteSVM,
    organization: Organization,
    interface: &'static str,
    implementation: &'static str,
    approve: bool,
) -> Result<Published, Failure> {
    let mut catalog = catalog(&organization);
    let compiled = catalog.compile_interface(interface).map_err(report)?;
    let interface_name = compiled.id.name.clone();
    let interface_document = compiled.bytes.clone();
    let compiled = catalog.compile_implementation(implementation).map_err(report)?;
    let implementation_name = compiled.id.name.clone();
    let implementation_document = compiled.bytes.clone();

    let interface_index = organization.index(DocumentKind::Interface, &interface_name);
    let interface_version = organization.publish_head(svm, &interface_name, &interface_document)?;
    let implementation_index = organization.index(DocumentKind::Implementation, &implementation_name);
    let implementation_version =
        organization.publish(svm, &implementation_name, &implementation_document, Some(interface_index))?;

    if approve {
        let version = DocumentTarget::of(&implementation_document)?.version;
        organization.approve(svm, &organization.approval(&interface_index, &implementation_index), &version)?;
    }

    let accounts = VerifyAccounts { interface_index, implementation_index, interface_version, implementation_version };

    Ok(Published { organization, accounts, interface, implementation })
}

impl Published {
    /// The interface, the implementation, and `intent`, with the organization's address as the
    /// publisher. `fee_payer` pays the fee and the rent of the plan.
    pub fn compile(&self, intent: &str, fee_payer: &Address) -> Result<Documents, Failure> {
        let mut catalog = catalog(&self.organization);
        catalog.compile_interface(self.interface).map_err(report)?;
        catalog.compile_implementation(self.implementation).map_err(report)?;

        Ok(Documents::from_compiled(catalog.compile_intent(intent).map_err(report)?, fee_payer))
    }

    /// `begin_intent` for `documents` with no guarded accounts: the payers, the registry's accounts,
    /// the fee payer's intent scratch account, the System program, the implementation's account table, then
    /// `extra_accounts`, the accounts of a builder's last round.
    /// `builder_roles` holds the builder's role of each account of its instructions, and is empty for
    /// a static recipe.
    pub fn verify_instruction(
        &self,
        svm: &LiteSVM,
        documents: &Documents,
        extra_accounts: &[Address],
        builder_roles: &[registry::intent_args::BuilderRole],
        layout: SegmentLayout,
    ) -> Result<Instruction, Failure> {
        let accounts = &self.accounts;
        let fee_payer = Address::new_from_array(documents.fee_payer.0);
        let fixed = [
            pinocchio::sysvars::instructions::INSTRUCTIONS_ID,
            fee_payer,
            fee_payer,
            accounts.interface_index,
            accounts.implementation_index,
            accounts.interface_version,
            accounts.implementation_version,
        ];
        let scratch = registry::state::scratch::scratch_address(&fee_payer)?.0;
        let scratch = [
            AccountMeta { address: spec_address(&scratch), role: AccountRole::Writable },
            AccountMeta { address: intents_spec::Address::default(), role: AccountRole::Readonly },
        ];
        let implementation = implementation_accounts(svm, documents)?;
        let bumps = implementation.bumps;
        let builder_bumps = implementation.builder_bumps;
        let implementation = implementation.addresses;
        let readonly = |address: &Address| AccountMeta { address: spec_address(address), role: AccountRole::Readonly };
        let args = registry::BeginIntentArgs {
            intent: &documents.intent,
            builder_roles,
            outputs: &[],
            bumps: &bumps,
            builder_bumps: &builder_bumps,
            layout,
            nested: registry::intent_args::EncodedNestedIntents::NONE,
            builder_program_data: registry::intent_args::AccountCount::new(0),
        };
        let data = anchor_lang::InstructionData::data(&registry::instruction::BeginIntent { args });

        Ok(Instruction {
            program: spec_address(&registry::ID),
            accounts: fixed
                .iter()
                .map(readonly)
                .chain(scratch)
                .chain(implementation.iter().chain(extra_accounts).map(readonly))
                .collect(),
            data,
        })
    }
}

/// The layout of a segment of `built` instructions with no guarded accounts, which expires when a
/// plan made now does. [`with_verify`] adds the guarded accounts. `token.transfer` has no outputs.
pub fn unguarded(svm: &LiteSVM, built: u8, rent_cap: u64) -> SegmentLayout {
    let clock = Address::from_str_const("SysvarC1ock11111111111111111111111111111111");
    let data = svm.get_account(&clock).map(|account| account.data).unwrap_or_default();
    let now = data.get(32..40).and_then(|timestamp| timestamp.try_into().ok()).map_or(0, i64::from_le_bytes);
    let expires_at = u64::try_from(now).unwrap_or(0).saturating_add(intents_compiler::DEFAULT_VALID_FOR_SECONDS);

    SegmentLayout { rent_cap, guarded_accounts: registry::intent_args::AccountCount::new(0), built, expires_at }
}

/// The number of instructions of a plan with no onchain checks, which holds only the built ones.
pub fn built_count(plan: &Plan) -> u8 {
    u8::try_from(plan.transaction.instructions.len()).unwrap_or(u8::MAX)
}

/// The role of each account of the plan's instructions, in order. A builder's plan holds the roles
/// of the builder's own instructions.
pub fn builder_roles(plan: &Plan) -> Vec<registry::intent_args::BuilderRole> {
    plan.transaction
        .instructions
        .iter()
        .flat_map(|instruction| {
            instruction.accounts.iter().map(|meta| registry::intent_args::BuilderRole::new(meta.role))
        })
        .collect()
}

/// `plan` with `verify` first and `end_intent` after the built instructions, and the highest budget,
/// because the plan's budget does not include them. `verify` gains the guarded accounts of the
/// built instructions and the highest rent cap.
pub fn with_verify(plan: &Plan, verify: Instruction) -> Plan {
    let [verify, end] = guarded_checks(plan, verify);
    let built = plan.transaction.instructions.iter().cloned();
    let instructions = std::iter::once(verify).chain(built).chain([end]).collect();
    let budget =
        intents_planner::Budget { heap_size: plan.transaction.budget.heap_size, ..intents_planner::Budget::MAXIMUM };

    Plan { transaction: Transaction { instructions, budget, ..plan.transaction.clone() }, ..plan.clone() }
}

/// The layout and the 5 bytes of no nested intent end `begin_intent`'s data.
const LAYOUT_FROM_END: usize = intents_spec::invocation::verify_args::SEGMENT_LAYOUT_LEN + 5;
/// The fee payer's scratch account in `begin_intent`'s accounts.
const SCRATCH: usize = 7;

fn guarded_checks(plan: &Plan, mut verify: Instruction) -> [Instruction; 2] {
    let fee_payer = plan.transaction.fee_payer;
    let named = plan.transaction.instructions.iter().flat_map(|instruction| &instruction.accounts);
    let named = named.map(|meta| intents_guards::Meta { address: meta.address, role: meta.role });
    let guarded = intents_guards::guarded_addresses(named, &fee_payer);
    let readonly = |address: &intents_spec::Address| AccountMeta { address: *address, role: AccountRole::Readonly };

    let rent_cap_and_guarded =
        [&u64::MAX.to_le_bytes()[..], &[u8::try_from(guarded.len()).unwrap_or(u8::MAX)]].concat();
    let start = verify.data.len().checked_sub(LAYOUT_FROM_END);
    let layout = start.and_then(|start| verify.data.get_mut(start..)).and_then(|rest| rest.get_mut(..9));
    layout.into_iter().for_each(|layout| layout.copy_from_slice(&rent_cap_and_guarded));
    verify.accounts.extend(guarded.iter().map(readonly));

    let payer = AccountMeta { address: fee_payer, role: AccountRole::WritableSigner };
    let scratch = verify.accounts.get(SCRATCH).copied();
    let others = guarded.iter().filter(|address| **address != fee_payer).map(readonly);
    let end = Instruction {
        program: spec_address(&registry::ID),
        accounts: [payer].into_iter().chain(scratch).chain(others).collect(),
        data: intents_spec::END_INTENT.to_vec(),
    };

    [verify, end]
}

/// A transfer of the System program, as an instruction that no `begin_intent` covers.
pub fn system_transfer(from: &Address, to: &Address, lamports: u64) -> Instruction {
    const TRANSFER: u32 = 2;

    Instruction {
        program: spec_address(&crate::client::system_program()),
        accounts: vec![
            AccountMeta { address: spec_address(from), role: AccountRole::WritableSigner },
            AccountMeta { address: spec_address(to), role: AccountRole::Writable },
        ],
        data: [TRANSFER.to_le_bytes().as_slice(), &lamports.to_le_bytes()].concat(),
    }
}

/// `plan` with `before` first and `after` last.
pub fn around(plan: &Plan, before: Instruction, after: Instruction) -> Plan {
    let instructions =
        std::iter::once(before).chain(plan.transaction.instructions.iter().cloned()).chain([after]).collect();

    Plan { transaction: Transaction { instructions, ..plan.transaction.clone() }, ..plan.clone() }
}

/// `plan` with each step of its `execute` changed by `change`.
pub fn with_steps<'p>(plan: &'p Plan, change: impl Fn(StepView<'p>) -> StepView<'p>) -> Result<Plan, Failure> {
    let unparsed = |error: intents_spec::SpecError| failure(format!("{error:?}"));
    let position = plan.intents.first().and_then(|intent| intent.verify).ok_or_else(|| failure("no execute".into()))?;
    let execute = plan.transaction.instructions.get(position).ok_or_else(|| failure("no execute".into()))?;
    let data = execute.data.strip_prefix(&intents_spec::EXECUTE[..]).ok_or_else(|| failure("not execute".into()))?;
    let args = ExecuteArgsView::parse(data).map_err(unparsed)?;
    let writer = ExecuteArgsWriter {
        steps: args.steps().map(|step| step.map(&change)).collect::<Result<_, _>>().map_err(unparsed)?,
        expires_at: args.expires_at,
        issued_at: args.issued_at,
        principal: args.principal,
        relay_fee: args.relay_fee,
        guards: args.guards().collect::<Result<_, _>>().map_err(unparsed)?,
        labels: args.labels,
    };
    let mut changed = plan.clone();
    let instruction = changed.transaction.instructions.get_mut(position).ok_or_else(|| failure("no execute".into()))?;
    instruction.data = writer.instruction_data().map_err(unparsed)?;

    Ok(changed)
}

/// The implementation's accounts as the engine resolves them against `svm`.
pub struct ImplementationAccounts {
    /// The address of each account of the implementation's table.
    pub addresses: Vec<Address>,
    /// The canonical bump of each program address of the table.
    pub bumps: Vec<u8>,
    /// The builder bumps of a program recipe with no program address: the signing count only.
    pub builder_bumps: Vec<u8>,
}

pub fn implementation_accounts(svm: &LiteSVM, documents: &Documents) -> Result<ImplementationAccounts, Failure> {
    let payers = Payers { fee: &documents.fee_payer, rent: &documents.fee_payer };
    let mut recipe = Recipe::parse(&documents.interface, &documents.implementation, &documents.intent, payers)
        .map_err(|error| failure(error.to_string()))?;
    let mut chain = AccountMap::default();

    loop {
        let missing: Vec<_> = match recipe.resolve(&chain).map_err(|error| failure(error.to_string()))? {
            Resolution::Complete => break,
            Resolution::Missing(missing) => missing.addresses().copied().collect(),
        };
        let fetched = missing.iter().map(|address| fetch(svm, address)).collect();
        chain.insert_fetched(&missing, fetched);
    }

    let count = recipe.implementation().accounts().map_err(|error| failure(error.to_string()))?.len();

    let addresses = (0u8..)
        .take(count)
        .map(intents_spec::Index::new)
        .map(|account| recipe.address(account).map(|address| Address::new_from_array(address.0)))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| failure("an account is not resolved".into()))?;
    let bumps = recipe.bumps().map_err(|error| failure(error.to_string()))?.as_slice().to_vec();
    let builder_bumps = match recipe.implementation().recipe() {
        Ok(intents_spec::RecipeKind::Program) => vec![signing_count(&recipe, &chain)?],
        _ => Vec::new(),
    };

    Ok(ImplementationAccounts { addresses, bumps, builder_bumps })
}

/// The count of the builder call's accounts that sign the intent, which starts `{builder.bumps}`.
fn signing_count(recipe: &Recipe<'_>, chain: &AccountMap) -> Result<u8, Failure> {
    let call = recipe.builder_call(chain, &[]).map_err(|error| failure(error.to_string()))?;
    let addresses: Vec<intents_spec::Address> = call
        .accounts()
        .map(|account| account.map(|account| *account.address))
        .collect::<Result<_, _>>()
        .map_err(|error| failure(error.to_string()))?;
    let signing = addresses.iter().fold(Vec::new(), |mut signing, address| {
        if !signing.contains(&address) && recipe.signs_intent(address).unwrap_or(false) {
            signing.push(address);
        }

        signing
    });

    u8::try_from(signing.len()).map_err(|error| failure(error.to_string()))
}

pub fn spec_address(address: &Address) -> intents_spec::Address {
    intents_spec::Address(address.to_bytes())
}

pub fn catalog(organization: &Organization) -> Catalog {
    let definitions = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/chewing.glass"));

    Catalog::default()
        .with_publisher(&organization.name, spec_address(&organization.address))
        .compile_read_interfaces(&definitions.join("interfaces"))
        .compile_read_implementations(&definitions.join("implementations"))
}

pub fn report(report: intents_compiler::diagnostic::Report) -> Failure {
    failure(format!("{report:?}"))
}

/// A definition of `chewing.glass`, such as `interfaces/program.upgrade`. Each dot names a folder.
pub fn read(path: &str) -> Result<String, Failure> {
    let folders = match path.split_once('@') {
        Some((name, version)) => format!("{}/{version}", name.replace('.', "/")),
        None => path.replace('.', "/"),
    };

    std::fs::read_to_string(format!("{DEFINITIONS}/{folders}.json")).map_err(|error| failure(error.to_string()))
}

/// An intent of `chewing.glass/{interface}` by `chewing.glass/{implementation}`, with the JSON object
/// `inputs`. A name without a range takes the major version of its document in the tree.
pub fn intent_text(interface: &str, implementation: &str, inputs: &str) -> String {
    let (interface, implementation) = (ranged(interface), ranged(implementation));

    format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/{interface}",
            "implementation": "chewing.glass/{implementation}", "inputs": {inputs} }}"#
    )
}

/// `name` with its range, or with the caret range of the major version of its interface or
/// implementation in the tree. A name that the tree does not hold, such as a test builder's
/// document, takes `^1`.
pub fn ranged(name: &str) -> String {
    if name.contains('@') {
        return name.to_owned();
    }

    let major = ["interfaces", "implementations"].iter().find_map(|kind| tree_major(&format!("{kind}/{name}")));

    format!("{name}@^{}", major.unwrap_or_else(|| "1".to_owned()))
}

fn tree_major(path: &str) -> Option<String> {
    let document: serde_json::Value = serde_json::from_str(&read(path).ok()?).ok()?;
    let version = document.get("version")?.as_str()?;

    version.split('.').next().map(str::to_owned)
}
