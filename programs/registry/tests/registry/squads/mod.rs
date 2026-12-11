//! `chewing.glass/squads.v4.approve` and `chewing.glass/squads.v4.execute` against the mainnet Squads v4
//! program: a member votes for or executes a vault transaction, and `begin_intent` proves that the
//! transaction is the intent in the message. The vault transaction sends SOL from the vault, and its
//! witness is `chewing.glass/system.token.transfer`. The member is a keypair, or a bunker whose owner signs the
//! message.

mod admin;
mod administration;
mod approve;
mod attacks;
mod book_change;
mod checked;
mod config;
mod envelope;
mod execute;
mod kamino;
mod labels;
mod lookalike;
mod lookup;
mod measure;
mod ml_dsa_44;
mod new_account;
mod propose;
mod relay_fee;
mod relay_outflow;
mod release;
mod scope;
mod scratch;
mod signature_buffer;
mod token2022;

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_check_call::bunker::{self as bunker_call, BunkerAddresses, BunkerCall, BunkerState};
use sdp_intents_compiler::Catalog;
use sdp_intents_planner::{Instruction, Plan};
use sdp_intents_program_testing::{definitions, send_instructions, Documents};
use sdp_intents_squads::{self as squads, Member, VaultTransaction, ALL_PERMISSIONS};

use crate::fixture::{DocumentTarget, Named, Organization};
use crate::intents::{catalog, read, report, spec_address, system_transfer};
use crate::svm::{failure, funded, lamports, svm, Failure, SOL};
use sdp_intents_spec::wire::DocumentKind;

const TEST_BUILDER_TRANSFER: &str = include_str!("../../../../test-builder/fixtures/test-builder-transfer.json");
/// A static transfer that sends 2 SOL whatever amount the intent states, so its guards fail.
const OVERDRAWN_TRANSFER: &str = include_str!("overdrawn-transfer.json");
/// `system.token.transfer` under another name: the same template, recipe and version.
const LOOKALIKE_TRANSFER: &str = include_str!("lookalike-transfer.json");
/// A transfer by an endpoint, which the registry cannot build again when the transaction runs.
const REMOTE_TRANSFER: &str = include_str!("remote-transfer.json");
const SQUADS_BUILDER: &[u8] = include_bytes!("../../../../target/deploy/squads_builder.so");
const BUNKER: &[u8] = include_bytes!("../../../../target/deploy/bunker.so");
/// `ProgramConfig`: the discriminator, the authority, the creation fee, the treasury, and 64
/// reserved bytes.
const PROGRAM_CONFIG_DISCRIMINATOR: [u8; 8] = [0xc4, 0xd2, 0x5a, 0xe7, 0x90, 0x95, 0x8c, 0x3f];
/// The status of a proposal follows its multisig and its transaction index.
const PROPOSAL_STATUS: usize = 8 + 32 + 8;
const ACTIVE: u8 = 1;
const APPROVED: u8 = 3;
/// The index of the vault transaction that the setup stores. A proposal takes the next one.
const TRANSACTION_INDEX: u64 = 1;
const NEXT_INDEX: u64 = 2;

/// The checks line of a stored transaction's nested block: its stored checks, or nothing.
const CHECKED: &str = "Checked: guarantees, instructions";
const NOT_CHECKED: &str = "Checked: none";
const SYSTEM_TRANSFER_ID: &str = "chewing.glass/system.token.transfer@1.0.3";
const LOOKALIKE_TRANSFER_ID: &str = "chewing.glass/system.token.lookalikeTransfer@1.0.2";

struct Setup {
    svm: LiteSVM,
    organization: Organization,
    proposer: Keypair,
    voter: Address,
    multisig: Address,
    vault: Address,
    to: Address,
}

impl Setup {
    fn vault_label(&self) -> String {
        format!(r#"{} ("multisig vault 0")"#, self.vault)
    }

    /// A Ledger signs an offchain message of at most 1,212 bytes of printable ASCII and line breaks.
    fn fits_a_ledger(text: &str) -> bool {
        text.len() <= 1_212 && text.bytes().all(|byte| byte == b'\n' || (b' '..=b'~').contains(&byte))
    }

    /// The nested block of the transfer of 1 SOL from the vault to `to`, with its `checks` line.
    fn transfer_block(&self, checks: &str) -> String {
        format!("\n  {SYSTEM_TRANSFER_ID}\n  transfer 1 SOL from {} to {}\n  {checks}", self.vault_label(), self.to)
    }
}

/// Plans `documents` for the voter, with each witness and the steps of a stated flow.
fn prepare_for_voter(
    setup: &Setup,
    documents: &Documents,
    witnesses: &[sdp_intents_planner::Witness<'_>],
    stated_steps: &[Vec<u8>],
) -> Result<Plan, Failure> {
    let request = sdp_intents_planner::PlanRequest {
        intents: vec![sdp_intents_planner::IntentDocuments { witnesses, stated_steps, ..documents.as_intent() }],
        ..documents.request()
    };

    sdp_intents_program_testing::prepare_request(&setup.svm, &request, Vec::new())
        .map_err(|error| failure(format!("{error:?}")))
}

/// A multisig of a proposer and `voter`, with a threshold of 1, and its first vault transaction.
fn setup(voter: &Address, permissions: u8) -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let squads_program = solana(&squads::SQUADS_PROGRAM);
    let squads_binary = sdp_intents_program_testing::fixture_program(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/program-testing"),
        "squads_v4.so",
    )
    .map_err(failure)?;
    svm.add_program(squads_program, &squads_binary).map_err(|error| failure(format!("{error:?}")))?;
    svm.add_program(squads_builder::ID, SQUADS_BUILDER).map_err(|error| failure(format!("{error:?}")))?;

    let treasury = Address::new_unique();
    set_program_config(&mut svm, &treasury)?;
    let organization = publish(&mut svm)?;

    let proposer = funded(&mut svm, 10 * SOL)?;
    let create_key = Keypair::new();
    let members = [
        Member { key: spec_address(&proposer.pubkey()), permissions: ALL_PERMISSIONS },
        Member { key: spec_address(voter), permissions },
    ];
    let create_key_address = spec_address(&create_key.pubkey());
    let create =
        squads::create_multisig(&members, 1, &create_key_address, &spec_address(&treasury)).map_err(failure)?;
    send(&mut svm, &proposer, &[create], &[&proposer, &create_key])?;

    let multisig = squads::multisig_address(&create_key_address).map_err(failure)?;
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

    Ok(Setup { svm, organization, proposer, voter: *voter, multisig: solana(&multisig), vault: solana(&vault), to })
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
            organization.publish(svm, &name, &document, Some(interface_index))?;

            let version = DocumentTarget::of(&document)?.version;
            organization.approve(svm, &organization.approval(&interface_index, &implementation_index), &version)?;
        }
    }

    Ok(organization)
}

/// The interfaces that the tests read from the definitions, with their Squads implementations: the
/// config changes, the rejection and the cancellation.
const FILED_PAIRS: [(&str, &str); 10] = [
    ("labels.add", "sdp.labels.add"),
    ("labels.remove", "sdp.labels.remove"),
    ("multisig.reject", "squads.v4.reject"),
    ("multisig.cancel", "squads.v4.cancel"),
    ("multisig.approveConfig", "squads.v4.approveConfig"),
    ("multisig.executeConfig", "squads.v4.executeConfig"),
    ("multisig.proposeAddMember", "squads.v4.proposeAddMember"),
    ("multisig.proposeRemoveMember", "squads.v4.proposeRemoveMember"),
    ("multisig.proposeThreshold", "squads.v4.proposeThreshold"),
    ("multisig.proposeTimeLock", "squads.v4.proposeTimeLock"),
];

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
}

/// The proposal by `setup.voter` of the stored transfer again, at the next index. The proposal
/// states the transfer as an intent. `fee_payer` pays the fee and the rent.
fn propose_plan(setup: &Setup, fee_payer: &Address) -> Result<Plan, Failure> {
    propose_plan_of(setup, fee_payer, Transfer::Static)
}

fn propose_plan_of(setup: &Setup, fee_payer: &Address, transfer: Transfer) -> Result<Plan, Failure> {
    propose_transfer(setup, fee_payer, transfer, &ProposalOptions::default())
}

/// The proposer's optional inputs: the Unix time after which the stored checks refuse to run, the
/// lookup tables that the stored message loads keys from, and the lamports that the vault may lose
/// beyond what the intent states.
#[derive(Default)]
struct ProposalOptions {
    expires_at: Option<u64>,
    lookup_tables: Vec<Address>,
    rent_cap: Option<u64>,
}

impl ProposalOptions {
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

    propose(setup, catalog, &transaction, fee_payer, &[], options)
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
/// fee, and the voter pays the rent: a bunker's relayer never pays a bunker's rent.
fn propose(
    setup: &Setup,
    mut catalog: Catalog,
    transaction: &str,
    fee_payer: &Address,
    stated_steps: &[Vec<u8>],
    options: &ProposalOptions,
) -> Result<Plan, Failure> {
    let options = options.json();
    let intent = format!(
        r#"{{
  "spec": "sdp-intents@2",
  "kind": "intent",
  "interface": "chewing.glass/multisig.propose@^1",
  "implementation": "chewing.glass/squads.v4.propose@^1",
  "inputs": {{
    "member": "{}",
    "multisig": "{}",
    "transactionIndex": "{NEXT_INDEX}",
    "transaction": {transaction}{options}
  }}
}}"#,
        setup.voter, setup.multisig,
    );
    catalog.compile_interface(definitions::MULTISIG_PROPOSE).map_err(report)?;
    catalog.compile_implementation(definitions::SQUADS_V4_PROPOSE).map_err(report)?;
    let documents = Documents::from_compiled(catalog.compile_intent(&intent).map_err(report)?, fee_payer)
        .with_rent_payer(&setup.voter);

    prepare_for_voter(setup, &documents, &[], stated_steps)
}

/// `vote` by `setup.voter` on the transaction at `index`. `fee_payer` pays the fee and the rent.
fn vote_documents(setup: &Setup, vote: Vote, index: u64, fee_payer: &Address) -> Result<Documents, Failure> {
    let verb = vote.verb();
    let intent = format!(
        r#"{{
  "spec": "sdp-intents@2",
  "kind": "intent",
  "interface": "chewing.glass/multisig.{verb}@^2",
  "implementation": "chewing.glass/squads.v4.{verb}@^2",
  "inputs": {{ "member": "{}", "multisig": "{}", "transactionIndex": "{index}" }}
}}"#,
        setup.voter, setup.multisig,
    );

    compile(&setup.organization, vote.interface(), vote.implementation(), &intent, fee_payer)
}

/// The plan of `vote` on the transaction at `index`, with the transfer of 1 SOL as its witness.
fn vote_plan(setup: &Setup, vote: Vote, index: u64, fee_payer: &Address) -> Result<Plan, Failure> {
    vote_plan_of(setup, vote, index, fee_payer, Transfer::Static)
}

/// The plan of `vote` on the transaction at `index`, with the transfer that `transfer` builds as its
/// witness.
fn vote_plan_of(
    setup: &Setup,
    vote: Vote,
    index: u64,
    fee_payer: &Address,
    transfer: Transfer,
) -> Result<Plan, Failure> {
    let documents = vote_documents(setup, vote, index, fee_payer)?;
    let witness = witness_documents(setup, transfer, SOL)?;

    prepare_for_voter(setup, &documents, &[witness.as_witness(spec_address(&setup.vault))], &[])
}

/// The proposer approves the proposal itself, which meets the threshold of 1.
fn approve_as_proposer(setup: &mut Setup) -> Result<(), Failure> {
    let multisig = spec_address(&setup.multisig);
    let approve =
        squads::approve(&multisig, TRANSACTION_INDEX, &spec_address(&setup.proposer.pubkey())).map_err(failure)?;
    let proposer = setup.proposer.insecure_clone();

    send(&mut setup.svm, &proposer, &[approve], &[&proposer])
}

/// A SOL transfer of `amount` from the vault, as the witness of the vote's output.
fn witness_documents(setup: &Setup, transfer: Transfer, amount: u64) -> Result<Documents, Failure> {
    let intent = format!(
        r#"{{
  "spec": "sdp-intents@2",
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
fn keypair_setup(permissions: u8) -> Result<(Setup, Keypair), Failure> {
    let voter = Keypair::new();
    let mut setup = setup(&voter.pubkey(), permissions)?;
    setup.svm.airdrop(&voter.pubkey(), SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;

    Ok((setup, voter))
}

fn proposal_status(setup: &Setup, index: u64) -> Option<u8> {
    let multisig = spec_address(&setup.multisig);
    let proposal = squads::proposal_address(&multisig, index).ok()?;

    setup.svm.get_account(&solana(&proposal))?.data.get(PROPOSAL_STATUS).copied()
}

/// A newly opened bunker votes for the multisig. The vault holds 1 SOL for rent.
fn new_bunker_setup(owner: &Keypair, permissions: u8) -> Result<(Setup, Keypair), Failure> {
    let owner_address = spec_address(&owner.pubkey());
    let bunker = bunker_addresses(&owner_address)?;
    let mut setup = setup(&solana(&bunker.vault()), permissions)?;
    add_bunker(&mut setup.svm)?;
    let relayer = funded(&mut setup.svm, SOL)?;
    setup.svm.airdrop(&solana(&bunker.vault()), SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;

    let text = open_text(&owner_address, "mainnet")?;
    let signature: [u8; 64] = owner.sign_message(text.as_bytes()).into();
    let open = bunker_call::SignedOpen {
        kind: bunker_call::OwnerKind::Ed25519,
        signature: bunker_call::TextSignature::ed25519_text(&signature),
    };
    let opening = opening(&spec_address(&relayer.pubkey()), &owner_address, open)?;
    send(&mut setup.svm, &relayer, &opening.instructions, &[&relayer, &opening.create_key])?;

    Ok((setup, relayer))
}

fn bunker_setup(owner: &Keypair, permissions: u8) -> Result<(Setup, Keypair), Failure> {
    let (mut setup, relayer) = new_bunker_setup(owner, permissions)?;
    use_legacy_scope(&mut setup, &spec_address(&owner.pubkey()))?;

    Ok((setup, relayer))
}

/// Models a bunker opened before the default scope changed.
fn use_legacy_scope(setup: &mut Setup, owner: &sdp_intents_spec::Address) -> Result<(), Failure> {
    use sdp_intents_bunker_text::{bunker_account_len, ScopeMode, BUNKER_SCOPE_LEN_OFFSET, BUNKER_SCOPE_MODE_OFFSET};

    let address = solana(&bunker_addresses(owner)?.bunker());
    let mut account = setup.svm.get_account(&address).ok_or_else(|| failure("no bunker".to_owned()))?;
    let absent = || failure("short bunker account".to_owned());
    let mode = account.data.get_mut(8 + BUNKER_SCOPE_MODE_OFFSET).ok_or_else(absent)?;
    *mode = ScopeMode::Open.get();
    let count = account.data.get_mut(8 + BUNKER_SCOPE_LEN_OFFSET..).ok_or_else(absent)?;
    let (count, _) = count.split_first_chunk_mut::<4>().ok_or_else(absent)?;
    *count = 0u32.to_le_bytes();
    account.data.truncate(bunker_account_len(0).ok_or_else(absent)?);
    account.lamports = setup.svm.minimum_balance_for_rent_exemption(account.data.len());

    setup.svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))
}

/// The pause authority of the bunker program in every test.
fn pause_authority() -> Keypair {
    Keypair::new_from_array([9; 32])
}

/// The bunker program and its legacy pause account.
fn add_bunker(svm: &mut LiteSVM) -> Result<(), Failure> {
    svm.add_program(bunker::ID, BUNKER).map_err(|error| failure(format!("{error:?}")))?;

    use anchor_lang::Discriminator;

    let data = [bunker::BunkerPauseV1::DISCRIMINATOR, pause_authority().pubkey().as_ref(), &[0]].concat();
    let account = solana_account::Account {
        lamports: svm.minimum_balance_for_rent_exemption(data.len()),
        data,
        owner: bunker::ID,
        executable: false,
        rent_epoch: 0,
    };

    svm.set_account(solana(&sdp_intents_bunker_text::BUNKER_PAUSE), account)
        .map_err(|error| failure(format!("{error:?}")))
}

/// The create key of the bunker of `owner` in a test. It derives from the owner, so a test finds the
/// bunker of an owner.
fn create_key(owner: &sdp_intents_spec::Address) -> Keypair {
    Keypair::new_from_array(anchor_lang::sha256(&[b"test create key".as_slice(), &owner.0].concat()))
}

/// Vault 0 of the bunker of `owner`.
fn bunker_addresses(owner: &sdp_intents_spec::Address) -> Result<BunkerAddresses, Failure> {
    BunkerAddresses::opened_by(&spec_address(&create_key(owner).pubkey())).map_err(failure)
}

/// The text that `owner` signs to open its bunker on `cluster`.
fn open_text(owner: &sdp_intents_spec::Address, cluster: &str) -> Result<String, Failure> {
    bunker_call::open_text(&spec_address(&create_key(owner).pubkey()), cluster).map_err(failure)
}

/// The open of the bunker of an owner, which also creates the lookup of vault 0. The create key
/// signs beside the payer.
struct Opening {
    instructions: Vec<Instruction>,
    create_key: Keypair,
}

fn opening(
    payer: &sdp_intents_spec::Address,
    owner: &sdp_intents_spec::Address,
    signed: bunker_call::SignedOpen<'_>,
) -> Result<Opening, Failure> {
    let create_key = create_key(owner);
    let open = bunker_call::BunkerOpen { create_key: spec_address(&create_key.pubkey()), owner: *owner, signed };
    let instructions = vec![bunker_call::open_instruction(payer, &open).map_err(failure)?];

    Ok(Opening { instructions, create_key })
}

/// The bunker's call for `plan` on lane 0, with the nonces that the bunker's account holds.
fn bunker_call(setup: &mut Setup, plan: &Plan, owner: &Keypair) -> Result<BunkerCall, Failure> {
    bunker_call_in(setup, plan, owner, 0)
}

fn bunker_call_in(setup: &Setup, plan: &Plan, owner: &Keypair, lane: u8) -> Result<BunkerCall, Failure> {
    let addresses = bunker_addresses(&spec_address(&owner.pubkey()))?;

    bunker_call_of(setup, plan, owner, addresses, lane)
}

/// The call for `plan` of the bunker at `addresses`, whose owner is now `owner`.
fn bunker_call_of(
    setup: &Setup,
    plan: &Plan,
    owner: &Keypair,
    addresses: BunkerAddresses,
    lane: u8,
) -> Result<BunkerCall, Failure> {
    let owner = spec_address(&owner.pubkey());
    let nonces =
        setup.svm.get_account(&solana(&addresses.bunker())).and_then(|account| bunker_call::nonces(&account.data));
    let issued_at = u64::try_from(setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp)
        .map_err(|error| failure(error.to_string()))?;
    let lane = bunker_call::Lane::try_from(lane).map_err(|_| failure(format!("no lane {lane}")))?;
    let state = BunkerState {
        owner: &owner,
        addresses,
        owner_kind: bunker_call::OwnerKind::Ed25519,
        nonces,
        lane,
        cluster: "mainnet",
        issued_at,
        maximum: bunker_call::MessageAge::DEFAULT,
    };

    BunkerCall::from_plan(plan, &state).map_err(failure)
}

/// Sends the bunker's call with the owner's signature over `text`.
fn send_signed(
    setup: &mut Setup,
    owner: &Keypair,
    relayer: &Keypair,
    call: &BunkerCall,
    text: &str,
) -> Result<(), Failure> {
    let signed = BunkerCall { text: text.to_owned(), ..call.clone() };

    send_signed_with(setup, owner, relayer, &signed, &[])
}

/// Sends `call` with the owner's signature of its text. The relayer and `new_signers` sign the
/// transaction.
fn send_signed_with(
    setup: &mut Setup,
    owner: &Keypair,
    relayer: &Keypair,
    call: &BunkerCall,
    new_signers: &[&Keypair],
) -> Result<(), Failure> {
    let signature: [u8; 64] = owner.sign_message(call.text.as_bytes()).into();
    let transaction = bunker_call::signed_transaction(
        call,
        &bunker_call::TextSignature::ed25519_text(&signature),
        &spec_address(&relayer.pubkey()),
    )
    .map_err(failure)?;
    let signers: Vec<&Keypair> = core::iter::once(relayer).chain(new_signers.iter().copied()).collect();

    send(&mut setup.svm, relayer, &transaction.instructions, &signers)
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

fn solana(address: &sdp_intents_spec::Address) -> Address {
    Address::new_from_array(address.0)
}
