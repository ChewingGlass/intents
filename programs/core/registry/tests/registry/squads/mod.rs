//! `chewing.glass/squads.v4.approve` and `chewing.glass/squads.v4.execute` against the mainnet Squads v4
//! program: a member votes for or executes a vault transaction, which stores a `registry.execute` of
//! one intent. The registry prints that intent in the member's text. Most of the vault transactions
//! send SOL from the vault with `chewing.glass/system.token.transfer`. The member is a keypair, or a
//! Vector account whose owner signs the text.

mod administration;
mod approve;
mod attacks;
mod batch;
mod batch_attacks;
mod batch_parts;
mod checked;
mod config;
mod execute;
mod history_fixture;
mod kamino;
mod labels;
mod lookalike;
mod lookup;
mod measure;
pub(crate) mod new_account;
mod propose;
mod raw_batch;
mod release;
mod scope;
mod stored_signer;
pub(crate) mod token2022;
mod vector_member;

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_compiler::Catalog;
use intents_planner::{Instruction, Plan};
use intents_program_testing::{definitions, send_instructions, Documents};
use intents_squads::{self as squads, VaultTransaction, ALL_PERMISSIONS};

use crate::fixture::{DocumentTarget, Named, Organization};
use crate::intents::{catalog, read, report, spec_address, system_transfer};
use crate::svm::{failure, funded, lamports, svm, Failure, SOL};
use crate::vector::PlanTerms;
use checked::stored_execute;
use intents_spec::wire::DocumentKind;
use vector_member::{Member, Scoping};

const TEST_BUILDER_TRANSFER: &str =
    include_str!("../../../../../testing/test-builder/fixtures/test-builder-transfer.json");
/// A static transfer that sends 2 SOL whatever amount the intent states, so its guards fail.
const OVERDRAWN_TRANSFER: &str = include_str!("overdrawn-transfer.json");
/// `system.token.transfer` under another name: the same template, recipe and version.
const LOOKALIKE_TRANSFER: &str = include_str!("lookalike-transfer.json");
/// A transfer by an endpoint, which the registry cannot build when the transaction runs.
const REMOTE_TRANSFER: &str = include_str!("remote-transfer.json");
const SQUADS_BUILDER: &[u8] = include_bytes!("../../../../../target/deploy/squads_builder.so");
/// `ProgramConfig`: the discriminator, the authority, the creation fee, the treasury, and 64
/// reserved bytes.
const PROGRAM_CONFIG_DISCRIMINATOR: [u8; 8] = [0xc4, 0xd2, 0x5a, 0xe7, 0x90, 0x95, 0x8c, 0x3f];
/// The status of a proposal follows its multisig and its transaction index.
const PROPOSAL_STATUS: usize = 8 + 32 + 8;
pub(crate) const ACTIVE: u8 = 1;
const REJECTED: u8 = 2;
const APPROVED: u8 = 3;
const EXECUTED: u8 = 5;
const CANCELLED: u8 = 6;
/// The index of the vault transaction that the setup stores. A proposal takes the next one.
const TRANSACTION_INDEX: u64 = 1;
pub(crate) const NEXT_INDEX: u64 = 2;

/// The checks line of a stored transaction's nested block: a stored `execute`, or another message.
const CHECKED: &str = "Checked: guarantees, instructions";
const NOT_CHECKED: &str = "Checked: none";
/// The start of the nested block of a stored message that is not one `execute`.
const UNKNOWN: &str = "\n  Unknown transaction, SHA-256 ";
const SYSTEM_TRANSFER_ID: &str = "chewing.glass/system.token.transfer@1.0.3";
const LOOKALIKE_TRANSFER_ID: &str = "chewing.glass/system.token.lookalikeTransfer@1.0.2";

pub(crate) struct Setup {
    pub(crate) svm: LiteSVM,
    organization: Organization,
    proposer: Keypair,
    voter: Address,
    /// The account that takes the multisig program's creation fee.
    treasury: Address,
    multisig: Address,
    vault: Address,
    to: Address,
    /// The Vector terms of a voter that is a Vector wallet's system wallet, which the voter's plans state.
    vector_terms: Option<PlanTerms>,
}

impl Setup {
    fn vault_label(&self) -> String {
        format!(r#"{} ("multisig vault 0")"#, self.vault)
    }

    /// A Ledger signs an offchain message of at most 1,212 bytes of printable ASCII and line breaks.
    fn fits_a_ledger(text: &str) -> bool {
        text.len() <= 1_212 && text.bytes().all(|byte| byte == b'\n' || (b' '..=b'~').contains(&byte))
    }

    /// The nested block of the transfer of 1 SOL from the vault to `to`.
    fn transfer_block(&self) -> String {
        format!("\n  {SYSTEM_TRANSFER_ID}\n  transfer 1 SOL from {} to {}\n  {CHECKED}", self.vault_label(), self.to)
    }
}

/// Plans `documents` for the voter. `nested` is the instruction data of each stored `execute` that the
/// documents vote on.
fn prepare_for_voter(setup: &Setup, documents: &Documents, nested: &[Vec<u8>]) -> Result<Plan, Failure> {
    let request = intents_planner::PlanRequest {
        intents: vec![intents_planner::IntentDocuments { nested, ..documents.as_intent() }],
        ..documents.request()
    };

    prepare_voter_request(setup, request)
}

/// Plans `request`, with the Vector terms of the voter when it is a Vector wallet's system wallet. A
/// relayer pays only the fee, so the voter pays the rent of a relayed plan.
fn prepare_voter_request(setup: &Setup, request: intents_planner::PlanRequest<'_>) -> Result<Plan, Failure> {
    let voter = spec_address(&setup.voter);
    let request = match setup.vector_terms {
        None => request,
        Some(terms) => intents_planner::PlanRequest {
            payers: match terms.relay_fee {
                Some(_) => intents_planner::Payers { rent: &voter, ..request.payers },
                None => request.payers,
            },
            principal: Some(voter),
            issued_at: terms.issued_at,
            relay_fee: terms.relay_fee,
            ..request
        },
    };

    intents_program_testing::prepare_request(&setup.svm, &request, Vec::new())
        .map_err(|error| failure(format!("{error:?}")))
}

/// A multisig of a proposer and `voter`, with a threshold of 1, and its first vault transaction.
fn setup(voter: &Address, permissions: u8) -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let squads_program = solana(&squads::SQUADS_PROGRAM);
    let squads_binary = intents_program_testing::fixture_program(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../../crates/testing/program-testing"),
        "squads_v4.so",
    )
    .map_err(failure)?;
    svm.add_program(squads_program, &squads_binary).map_err(|error| failure(format!("{error:?}")))?;
    svm.add_program(squads_builder::ID, SQUADS_BUILDER).map_err(|error| failure(format!("{error:?}")))?;

    let treasury = Address::new_unique();
    set_program_config(&mut svm, &treasury)?;
    let organization = publish(&mut svm)?;

    let proposer = funded(&mut svm, 10 * SOL)?;
    let multisig =
        create_multisig(&mut svm, &proposer, squads::Member { key: spec_address(voter), permissions }, &treasury)?;
    let vault = squads::vault_address(&multisig).map_err(failure)?;
    svm.airdrop(&solana(&vault), 5 * SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;

    let to = Address::new_unique();
    let proposer_address = spec_address(&proposer.pubkey());
    let transfer = [system_transfer(&solana(&vault), &to, SOL)];
    let stored = VaultTransaction {
        multisig: &multisig,
        index: TRANSACTION_INDEX,
        proposer: &proposer_address,
        instructions: &transfer,
    };
    send(&mut svm, &proposer, &stored.create().map_err(failure)?, &[&proposer])?;

    Ok(Setup {
        svm,
        organization,
        proposer,
        voter: *voter,
        treasury,
        multisig: solana(&multisig),
        vault: solana(&vault),
        to,
        vector_terms: None,
    })
}

/// A multisig of `proposer` and `other`, with a threshold of 1.
fn create_multisig(
    svm: &mut LiteSVM,
    proposer: &Keypair,
    other: squads::Member,
    treasury: &Address,
) -> Result<intents_spec::Address, Failure> {
    let create_key = Keypair::new();
    let members = [squads::Member { key: spec_address(&proposer.pubkey()), permissions: ALL_PERMISSIONS }, other];
    let create_key_address = spec_address(&create_key.pubkey());
    let create = squads::create_multisig(&members, 1, &create_key_address, &spec_address(treasury)).map_err(failure)?;
    send(svm, proposer, &[create], &[proposer, &create_key])?;

    squads::multisig_address(&create_key_address).map_err(failure)
}

/// Publishes `token.transfer` with `system.token.transfer`, and each vote's interface with its Squads
/// implementation, each implementation approved.
fn publish(svm: &mut LiteSVM) -> Result<Organization, Failure> {
    let organization = Organization::create(svm, "chewing.glass")?;
    let interfaces: [(&str, &str, &[&str]); 4] = [
        (
            "token.transfer",
            definitions::TOKEN_TRANSFER,
            &[
                definitions::SYSTEM_TRANSFER,
                definitions::SPL_TOKEN_TRANSFER,
                definitions::TOKEN_2022_TRANSFER,
                TEST_BUILDER_TRANSFER,
                REMOTE_TRANSFER,
                OVERDRAWN_TRANSFER,
                LOOKALIKE_TRANSFER,
            ],
        ),
        ("multisig.approve", definitions::MULTISIG_APPROVE, &[definitions::SQUADS_V4_APPROVE]),
        ("multisig.execute", definitions::MULTISIG_EXECUTE, &[definitions::SQUADS_V4_EXECUTE]),
        ("multisig.propose", definitions::MULTISIG_PROPOSE, &[definitions::SQUADS_V4_PROPOSE]),
    ];
    let config: Vec<(String, String, String)> = FILED_PAIRS
        .iter()
        .map(|(interface, implementation)| {
            Ok((
                (*interface).to_owned(),
                read(&format!("interfaces/{interface}"))?,
                read(&format!("implementations/{implementation}"))?,
            ))
        })
        .collect::<Result<_, Failure>>()?;
    let config_interfaces: Vec<(&str, &str, Vec<&str>)> = config
        .iter()
        .map(|(name, interface, implementation)| (name.as_str(), interface.as_str(), vec![implementation.as_str()]))
        .collect();
    let all = interfaces
        .iter()
        .map(|(name, interface, implementations)| (*name, *interface, implementations.to_vec()))
        .chain(config_interfaces);

    for (interface_name, interface, implementations) in all {
        let mut catalog = catalog(&organization);
        let interface_document = catalog.compile_interface(interface).map_err(report)?.bytes.clone();
        let interface_index = organization.index(DocumentKind::Interface, interface_name);
        organization.publish_head(svm, interface_name, &interface_document)?;

        for implementation in implementations {
            let compiled = catalog.compile_implementation(implementation).map_err(report)?;
            let name = compiled.id.name.clone();
            let document = compiled.bytes.clone();
            let implementation_index = organization.index(DocumentKind::Implementation, &name);
            let published = organization.publish(svm, &name, &document, Some(interface_index))?;

            let version = DocumentTarget::of(&document)?.version;
            let approval = organization.approval(&interface_index, &implementation_index);
            if PINNED.contains(&name.as_str()) {
                organization.pin_builder(svm, &approval, &published, &version, &squads_builder::ID)?;
            }

            organization.approve(svm, &approval, &version)?;
        }
    }

    Ok(organization)
}

/// The interfaces that the tests read from the definitions, with their Squads implementations: the
/// config changes, the rejection, the cancellation and the batches.
const FILED_PAIRS: [(&str, &str); 16] = [
    ("labels.add", "intents.labels.add"),
    ("labels.remove", "intents.labels.remove"),
    ("multisig.reject", "squads.v4.reject"),
    ("multisig.cancel", "squads.v4.cancel"),
    ("multisig.approveConfig", "squads.v4.approveConfig"),
    ("multisig.executeConfig", "squads.v4.executeConfig"),
    ("multisig.proposeAddMember", "squads.v4.proposeAddMember"),
    ("multisig.proposeRemoveMember", "squads.v4.proposeRemoveMember"),
    ("multisig.proposeThreshold", "squads.v4.proposeThreshold"),
    ("multisig.proposeTimeLock", "squads.v4.proposeTimeLock"),
    ("multisig.createBatch", "squads.v4.createBatch"),
    ("multisig.addToBatch", "squads.v4.addToBatch"),
    ("multisig.activateBatch", "squads.v4.activateBatch"),
    ("multisig.approveBatch", "squads.v4.approveBatch"),
    ("multisig.executeBatch", "squads.v4.executeBatch"),
    ("multisig.closeReview", "squads.v4.closeReview"),
];

/// The implementations that run as a direct op, so the organization pins their builder.
const PINNED: [&str; 2] = ["squads.v4.execute", "squads.v4.executeBatch"];

/// How the vault's transfer is built: by the static `system.token.transfer`, by the test builder,
/// whose first round asks for an extra account, or by an endpoint. The overdrawn transfer sends 2 SOL
/// whatever it states.
#[derive(Clone, Copy)]
enum Transfer {
    Static,
    Builder,
    Remote,
    Overdrawn,
    Lookalike,
}

impl Transfer {
    fn name(self) -> &'static str {
        match self {
            Self::Static => "system.token.transfer",
            Self::Builder => "test-builder-transfer",
            Self::Remote => "remote-transfer",
            Self::Overdrawn => "system.token.overdrawnTransfer",
            Self::Lookalike => "system.token.lookalikeTransfer",
        }
    }

    fn implementation(self) -> &'static str {
        match self {
            Self::Static => definitions::SYSTEM_TRANSFER,
            Self::Builder => TEST_BUILDER_TRANSFER,
            Self::Remote => REMOTE_TRANSFER,
            Self::Overdrawn => OVERDRAWN_TRANSFER,
            Self::Lookalike => LOOKALIKE_TRANSFER,
        }
    }
}

fn compile(
    organization: &Organization,
    interface: &str,
    implementation: &str,
    intent: &str,
    fee_payer: &Address,
) -> Result<Documents, Failure> {
    let mut catalog = catalog(organization);
    catalog.compile_interface(interface).map_err(report)?;
    catalog.compile_implementation(implementation).map_err(report)?;

    Ok(Documents::from_compiled(catalog.compile_intent(intent).map_err(report)?, fee_payer))
}

#[derive(Clone, Copy)]
enum Vote {
    Approve,
    Execute,
}

impl Vote {
    fn interface(self) -> &'static str {
        match self {
            Self::Approve => definitions::MULTISIG_APPROVE,
            Self::Execute => definitions::MULTISIG_EXECUTE,
        }
    }

    fn implementation(self) -> &'static str {
        match self {
            Self::Approve => definitions::SQUADS_V4_APPROVE,
            Self::Execute => definitions::SQUADS_V4_EXECUTE,
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Execute => "execute",
        }
    }

    fn range(self) -> &'static str {
        match self {
            Self::Approve => "^2",
            Self::Execute => "^3",
        }
    }
}

/// The proposal by `setup.voter` of the stored transfer again, at the next index. The proposal
/// states the transfer as an intent. `fee_payer` pays the fee and the rent.
pub(crate) fn propose_plan(setup: &Setup, fee_payer: &Address) -> Result<Plan, Failure> {
    propose_plan_of(setup, fee_payer, Transfer::Static)
}

fn propose_plan_of(setup: &Setup, fee_payer: &Address, transfer: Transfer) -> Result<Plan, Failure> {
    propose_transfer(setup, fee_payer, transfer, &ProposalOptions::default())
}

/// The proposer's optional inputs: the Unix time after which the stored `execute` refuses to run, the
/// lookup tables that the stored message loads keys from, and the lamports that the vault may lose
/// beyond what the intent states. `registry_rent_payer` is not an input of the intent. It names who
/// pays the registry's rent, and the voter pays when it is absent. `transaction_index` is the index
/// that the proposal takes, and `NEXT_INDEX` when it is absent.
#[derive(Default)]
pub(crate) struct ProposalOptions {
    transaction_index: Option<u64>,
    expires_at: Option<u64>,
    lookup_tables: Vec<Address>,
    rent_cap: Option<u64>,
    registry_rent_payer: Option<Address>,
}

impl ProposalOptions {
    /// No optional input, at `index`.
    pub(crate) fn at(index: u64) -> Self {
        Self { transaction_index: Some(index), ..Self::default() }
    }

    /// The inputs as JSON members, each after a comma.
    fn json(&self) -> String {
        let expiry = self.expires_at.map(|expires_at| format!(r#", "expiresAt": "{expires_at}""#));
        let tables = (!self.lookup_tables.is_empty()).then(|| {
            let tables: Vec<String> = self.lookup_tables.iter().map(|table| format!(r#""{table}""#)).collect();

            format!(r#", "lookupTables": [{}]"#, tables.join(", "))
        });

        let rent_cap = self.rent_cap.map(|rent_cap| format!(r#", "rentCap": "{rent_cap}""#));

        [expiry, tables, rent_cap].into_iter().flatten().collect()
    }
}

/// The proposal of the transfer with the proposer's `options`.
fn propose_transfer(
    setup: &Setup,
    fee_payer: &Address,
    transfer: Transfer,
    options: &ProposalOptions,
) -> Result<Plan, Failure> {
    let inputs = format!(
        r#"{{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{SOL}" }}"#,
        setup.vault, setup.to,
    );
    let transaction = stated_text("token.transfer", transfer.name(), &inputs);
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;
    catalog.compile_implementation(transfer.implementation()).map_err(report)?;

    propose(setup, catalog, &transaction, fee_payer, options)
}

/// A stated intent of `chewing.glass/{interface}` by `chewing.glass/{implementation}`, with the JSON
/// object `inputs`, as a proposal holds it. A name without a range takes `^1`.
fn stated_text(interface: &str, implementation: &str, inputs: &str) -> String {
    let (interface, implementation) = (crate::intents::ranged(interface), crate::intents::ranged(implementation));

    format!(
        r#"{{ "interface": "chewing.glass/{interface}", "implementation": "chewing.glass/{implementation}",
            "inputs": {inputs} }}"#
    )
}

/// The proposal by `setup.voter` at the next index of `transaction`, from [`stated_text`], with the
/// proposer's `options`. `catalog` holds the documents of the stated intent. `fee_payer` pays the
/// fee, and the voter pays the rent unless `options` name another rent payer.
fn propose(
    setup: &Setup,
    mut catalog: Catalog,
    transaction: &str,
    fee_payer: &Address,
    options: &ProposalOptions,
) -> Result<Plan, Failure> {
    let rent_payer = options.registry_rent_payer.unwrap_or(setup.voter);
    let index = options.transaction_index.unwrap_or(NEXT_INDEX);
    let options = options.json();
    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "chewing.glass/multisig.propose@^1",
  "implementation": "chewing.glass/squads.v4.propose@^1",
  "inputs": {{
    "member": "{}",
    "multisig": "{}",
    "transactionIndex": "{index}",
    "transaction": {transaction}{options}
  }}
}}"#,
        setup.voter, setup.multisig,
    );
    catalog.compile_interface(definitions::MULTISIG_PROPOSE).map_err(report)?;
    catalog.compile_implementation(definitions::SQUADS_V4_PROPOSE).map_err(report)?;
    let documents = Documents::from_compiled(catalog.compile_intent(&intent).map_err(report)?, fee_payer)
        .with_rent_payer(&rent_payer);

    prepare_for_voter(setup, &documents, &[])
}

/// `vote` by `setup.voter` on the transaction at `index`. `fee_payer` pays the fee and the rent.
fn vote_documents(setup: &Setup, vote: Vote, index: u64, fee_payer: &Address) -> Result<Documents, Failure> {
    let (verb, range) = (vote.verb(), vote.range());
    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "chewing.glass/multisig.{verb}@{range}",
  "implementation": "chewing.glass/squads.v4.{verb}@{range}",
  "inputs": {{ "member": "{}", "multisig": "{}", "transactionIndex": "{index}" }}
}}"#,
        setup.voter, setup.multisig,
    );

    compile(&setup.organization, vote.interface(), vote.implementation(), &intent, fee_payer)
}

/// The plan of `vote` on the transaction at `index`. The text of an approval shows the stored `execute`.
fn vote_plan(setup: &Setup, vote: Vote, index: u64, fee_payer: &Address) -> Result<Plan, Failure> {
    let documents = vote_documents(setup, vote, index, fee_payer)?;
    let stored = match vote {
        Vote::Approve => checked::stored_read(setup, index)?.map(|stored| stored.execute),
        Vote::Execute => None,
    };

    prepare_for_voter(setup, &documents, stored.as_slice())
}

/// The proposer approves the proposal itself, which meets the threshold of 1.
fn approve_as_proposer(setup: &mut Setup) -> Result<(), Failure> {
    let multisig = spec_address(&setup.multisig);
    let approve =
        squads::approve(&multisig, TRANSACTION_INDEX, &spec_address(&setup.proposer.pubkey())).map_err(failure)?;
    let proposer = setup.proposer.insecure_clone();

    send(&mut setup.svm, &proposer, &[approve], &[&proposer])
}

/// A SOL transfer of `amount` from the vault, as a proposal states it.
fn stated_transfer(setup: &Setup, transfer: Transfer, amount: u64) -> Result<Documents, Failure> {
    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/{}@^1",
  "inputs": {{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }}
}}"#,
        transfer.name(),
        setup.vault,
        setup.to,
    );

    compile(&setup.organization, definitions::TOKEN_TRANSFER, transfer.implementation(), &intent, &setup.vault)
}

/// A multisig whose voter is a keypair with `permissions`, which pays its own fee.
pub(crate) fn keypair_setup(permissions: u8) -> Result<(Setup, Keypair), Failure> {
    let voter = Keypair::new();
    let mut setup = setup(&voter.pubkey(), permissions)?;
    setup.svm.airdrop(&voter.pubkey(), SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;

    Ok((setup, voter))
}

pub(crate) fn proposal_status(setup: &Setup, index: u64) -> Option<u8> {
    let multisig = spec_address(&setup.multisig);
    let proposal = squads::proposal_address(&multisig, index).ok()?;

    setup.svm.get_account(&solana(&proposal))?.data.get(PROPOSAL_STATUS).copied()
}

/// Replaces each occurrence of `from` with `to`, which has the same length, and counts them.
fn replace_all(bytes: &mut [u8], from: &[u8], to: &[u8]) -> usize {
    let positions: Vec<usize> =
        bytes.windows(from.len()).enumerate().filter(|(_, window)| *window == from).map(|(at, _)| at).collect();
    positions.iter().for_each(|at| {
        if let Some(window) = bytes.get_mut(*at..at.saturating_add(to.len())) {
            window.copy_from_slice(to);
        }
    });

    positions.len()
}

/// The program config with no creation fee.
fn set_program_config(svm: &mut LiteSVM, treasury: &Address) -> Result<(), Failure> {
    let address = solana(&squads::program_config_address().map_err(failure)?);
    let data = [&PROGRAM_CONFIG_DISCRIMINATOR[..], &[0; 32], &0u64.to_le_bytes(), treasury.as_ref(), &[0; 64]].concat();
    let account = solana_account::Account {
        lamports: svm.minimum_balance_for_rent_exemption(data.len()),
        data,
        owner: solana(&squads::SQUADS_PROGRAM),
        executable: false,
        rent_epoch: 0,
    };

    svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))
}

fn send(
    svm: &mut LiteSVM,
    fee_payer: &Keypair,
    instructions: &[Instruction],
    signers: &[&Keypair],
) -> Result<(), Failure> {
    let sent = send_instructions(svm, &spec_address(&fee_payer.pubkey()), instructions, signers);
    svm.expire_blockhash();

    sent.map(drop).map_err(|error| failure(format!("{error:?}")))
}

fn solana(address: &intents_spec::Address) -> Address {
    Address::new_from_array(address.0)
}
