//! `token.transfer` and one implementation of it in the registry, and the helpers that change the
//! steps of a planned `execute`.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use intents_compiler::Catalog;
use intents_engine::{Payers, Recipe, Resolution};
use intents_planner::{AccountMap, AccountMeta, Instruction, Plan};
use intents_program_testing::{definitions, fetch, Documents};
use intents_spec::invocation::execute_args::{ExecuteArgsView, StepView};
use intents_spec::AccountRole;

use crate::fixture::{DocumentTarget, Organization};
use crate::svm::{failure, Failure};
use intents_spec::wire::DocumentKind;

const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions");
/// The organization folders that `read` looks in, in order.
const ORGANIZATIONS: [&str; 2] = ["solana.org", "chewing.glass"];

/// The registry accounts of a step: the indexes and the versions of its documents.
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

/// Publishes `token.transfer` and `implementation` under `solana.org`. The implementation is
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
    let organization = Organization::create(svm, "solana.org")?;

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
}

/// A transfer of the System program.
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

/// `plan` with each step of its `execute` changed by `change`.
pub fn with_steps<'p>(plan: &'p Plan, change: impl Fn(StepView<'p>) -> StepView<'p>) -> Result<Plan, Failure> {
    let unparsed = |error: intents_spec::SpecError| failure(format!("{error:?}"));
    let position = plan.intents.first().and_then(|intent| intent.verify).ok_or_else(|| failure("no execute".into()))?;
    let execute = plan.transaction.instructions.get(position).ok_or_else(|| failure("no execute".into()))?;
    let data = execute.data.strip_prefix(&intents_spec::EXECUTE[..]).ok_or_else(|| failure("not execute".into()))?;
    let args = ExecuteArgsView::parse(data).map_err(unparsed)?;
    let changed_args = ExecuteArgsView { steps: args.steps.iter().copied().map(change).collect(), ..args };
    let mut changed = plan.clone();
    let instruction = changed.transaction.instructions.get_mut(position).ok_or_else(|| failure("no execute".into()))?;
    instruction.data = changed_args.instruction_data().map_err(unparsed)?;

    Ok(changed)
}

/// The implementation's accounts as the engine resolves them against `svm`.
pub struct ImplementationAccounts {
    /// The address of each account of the implementation's table.
    pub addresses: Vec<Address>,
    /// The bytes stated to the builder of a program recipe that makes no choice: the signing count only.
    pub builder_stated: Vec<u8>,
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
    let builder_stated = match recipe.implementation().recipe() {
        Ok(intents_spec::RecipeKind::Program) => vec![signing_count(&recipe, &chain)?],
        _ => Vec::new(),
    };

    Ok(ImplementationAccounts { addresses, builder_stated })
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

/// The scope's record of a guard, with the executor PDA that the registry derives when it adds one.
pub fn guard_target(program: &Address, config: &Address) -> intents_spec::registry::scope::GuardTarget {
    let seeds = [intents_spec::registry::guard_hook::EXECUTOR_SEED, program.as_ref()];
    let (executor, executor_bump) = Address::find_program_address(&seeds, &registry::ID);

    intents_spec::registry::scope::GuardTarget {
        program: spec_address(program),
        config: spec_address(config),
        executor: spec_address(&executor),
        executor_bump,
        reserved: intents_spec::wire::Reserved::ZERO,
    }
}

/// A catalog of `organization` with every read interface, and each implementation of a read
/// interface, under the names that `read` gives them.
pub fn catalog(organization: &Organization) -> Catalog {
    let definitions =
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../definitions/solana.org/compiled"));
    let mut catalog = Catalog::default()
        .with_publisher(&organization.name, spec_address(&organization.address))
        .compile_read_interfaces(&definitions.join("interfaces"));

    let read_interfaces: Vec<String> = json_files(&definitions.join("interfaces"))
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .filter(|text| text.contains(r#""read": true"#))
        .filter_map(|text| Some(serde_json::from_str::<serde_json::Value>(&text).ok()?.get("id")?.as_str()?.to_owned()))
        .map(|id| format!(r#""implements": "{id}@"#))
        .collect();
    let implementations = ORGANIZATIONS
        .iter()
        .flat_map(|organization| {
            json_files(&std::path::Path::new(DEFINITIONS).join(organization).join("compiled/implementations"))
        })
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .map(|text| text.replace("\"chewing.glass/", "\"solana.org/"));
    for text in implementations.filter(|text| read_interfaces.iter().any(|implements| text.contains(implements))) {
        drop(catalog.compile_implementation(&text));
    }

    catalog
}

/// Every JSON file under `folder`.
fn json_files(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());

    entries
        .flat_map(|path| match path.is_dir() {
            true => json_files(&path),
            false => vec![path].into_iter().filter(|path| path.extension().is_some_and(|ext| ext == "json")).collect(),
        })
        .collect()
}

pub fn report(report: intents_compiler::diagnostic::Report) -> Failure {
    failure(format!("{report:?}"))
}

/// A definition, such as `interfaces/program.upgrade`, from the `compiled` folder of the first
/// organization that holds it. Each dot names a folder. One test organization, `solana.org`, publishes every document, so a
/// document of `chewing.glass` takes the name `solana.org`.
pub fn read(path: &str) -> Result<String, Failure> {
    let folders = match path.split_once('@') {
        Some((name, version)) => format!("{}/{version}", name.replace('.', "/")),
        None => path.replace('.', "/"),
    };
    let text = ORGANIZATIONS
        .iter()
        .find_map(|organization| {
            std::fs::read_to_string(format!("{DEFINITIONS}/{organization}/compiled/{folders}.json")).ok()
        })
        .ok_or_else(|| failure(format!("no organization holds {folders}")))?;

    Ok(text.replace("\"chewing.glass/", "\"solana.org/"))
}

/// An intent of `solana.org/{interface}` by `solana.org/{implementation}`, with the JSON object
/// `inputs`. A name without a range takes the major version of its document in the tree.
pub fn intent_text(interface: &str, implementation: &str, inputs: &str) -> String {
    let (interface, implementation) = (ranged(interface), ranged(implementation));

    format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/{interface}",
            "implementation": "solana.org/{implementation}", "inputs": {inputs} }}"#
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
