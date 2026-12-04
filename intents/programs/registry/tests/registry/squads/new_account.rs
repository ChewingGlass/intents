//! An intent whose signer input names a new account (`DESIGN.md`, 4.5). A bunker's caller generates
//! the key and co-signs the outer transaction. A Squads proposal names the transaction's ephemeral
//! signer 1, which Squads signs for while it executes the transaction.

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_squads::{ephemeral_signer_address, transaction_address, ALL_PERMISSIONS, INITIATE};

use super::*;
use crate::svm::send_plan;

/// A transfer to the new account, then an assign of it to `owner`. Both need the new account's
/// signature, and neither fails when the account holds lamports already.
const ACCOUNT_CREATE: &str = r#"{
  "spec": "sdp-intents@1.0",
  "kind": "interface",
  "id": "chewing.glass/account.create",
  "version": "1.0.0",
  "index": { "approveNewVersions": false, "approvals": { "chewing.glass/system.account.create": ["1.0.0"] } },
  "inputs": [
    { "name": "payer", "type": "address", "signer": true },
    { "name": "account", "type": "address", "signer": true },
    { "name": "lamports", "type": "u64" },
    { "name": "owner", "type": "address" }
  ],
  "outputs": [{ "name": "sol", "type": "mint" }],
  "display": "Create {inputs.account}",
  "postConditions": [
    { "outflow": { "from": "{inputs.payer}", "mint": "{outputs.sol}", "max": "{inputs.lamports}" },
      "message": "{inputs.payer} sends at most {inputs.lamports} lamports" },
    { "noOtherOutflows": { "from": "{inputs.payer}" }, "message": "nothing else leaves {inputs.payer}" }
  ]
}"#;

const SYSTEM_ACCOUNT_CREATE: &str = r#"{
  "spec": "sdp-intents@1.0",
  "kind": "implementation",
  "id": "chewing.glass/system.account.create",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/account.create@^1",
  "message": "create {inputs.account} with {inputs.lamports} lamports from {inputs.payer}, owned by {inputs.owner}",
  "recipe": {
    "kind": "static",
    "accounts": [
      { "name": "payer", "address": "{inputs.payer}", "writable": true, "signer": true },
      { "name": "account", "address": "{inputs.account}", "writable": true, "signer": true },
      { "name": "systemProgram", "address": "11111111111111111111111111111111" }
    ],
    "instructions": [
      { "program": "11111111111111111111111111111111", "accounts": ["payer", "account"],
        "data": [{ "value": "02000000", "encoding": "hex" }, { "value": "{inputs.lamports}", "encoding": "u64le" }] },
      { "program": "11111111111111111111111111111111", "accounts": ["account"],
        "data": [{ "value": "01000000", "encoding": "hex" }, { "value": "{inputs.owner}", "encoding": "address" }] }
    ],
    "outputs": { "sol": "systemProgram" }
  },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111"], "message": "only System instructions run" }
  ]
}"#;

const LAMPORTS: u64 = 1_000_000;
/// Any program: the new account holds no data, so its owner reads nothing.
const OWNER: Address = Address::new_from_array([7; 32]);

/// Publishes `account.create` with its System implementation, approved.
fn publish_account_create(setup: &mut Setup) -> Result<(), Failure> {
    let organization = &setup.organization;
    let mut catalog = catalog(organization);
    let interface = catalog.compile_interface(ACCOUNT_CREATE).map_err(report)?.bytes.clone();
    let interface_index = organization.create_interface(&mut setup.svm, "account.create")?;
    organization.publish(&mut setup.svm, "account.create", &interface, None)?;

    let implementation = catalog.compile_implementation(SYSTEM_ACCOUNT_CREATE).map_err(report)?.bytes.clone();
    let name = "system.account.create";
    let implementation_index = organization.create_implementation(&mut setup.svm, name, &interface_index)?;
    organization.publish(&mut setup.svm, name, &implementation, Some(interface_index))?;
    let version = DocumentTarget::of(&implementation)?.version;

    organization.approve(&mut setup.svm, &organization.approval(&interface_index, &implementation_index), &version)
}

fn account_inputs(payer: &Address, account: &Address, owner: &Address) -> String {
    format!(r#"{{ "payer": "{payer}", "account": "{account}", "lamports": "{LAMPORTS}", "owner": "{owner}" }}"#)
}

/// The intent of `account.create`. The fee payer of the plan is `fee_payer`.
struct Creation<'c> {
    payer: &'c Address,
    account: &'c Address,
    owner: &'c Address,
    fee_payer: &'c Address,
}

fn create_documents(setup: &Setup, creation: &Creation<'_>) -> Result<Documents, Failure> {
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/account.create@^1",
              "implementation": "chewing.glass/system.account.create@^1", "inputs": {} }}"#,
        account_inputs(creation.payer, creation.account, creation.owner)
    );
    let fee_payer = creation.fee_payer;

    compile(&setup.organization, ACCOUNT_CREATE, SYSTEM_ACCOUNT_CREATE, &intent, fee_payer)
}

/// The proposal of `account.create` from the vault, of the new account at `account`.
fn propose_create(setup: &Setup, member: &Address, account: &Address) -> Result<Plan, Failure> {
    let inputs = account_inputs(&setup.vault, account, &OWNER);
    let transaction = stated_text("account.create", "system.account.create", &inputs);
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(ACCOUNT_CREATE).map_err(report)?;
    catalog.compile_implementation(SYSTEM_ACCOUNT_CREATE).map_err(report)?;

    propose(setup, catalog, &transaction, member, &[], &ProposalOptions::default())
}

/// The ephemeral signer 1 of the proposal's transaction.
fn proposed_account(setup: &Setup) -> Result<Address, Failure> {
    let transaction = transaction_address(&spec_address(&setup.multisig), NEXT_INDEX).map_err(failure)?;

    Ok(solana(&ephemeral_signer_address(&transaction, 1).map_err(failure)?))
}

fn create_vote(setup: &Setup, vote: Vote, member: &Address, account: &Address) -> Result<Plan, Failure> {
    let documents = vote_documents(setup, vote, NEXT_INDEX, member)?;
    let creation = Creation { payer: &setup.vault, account, owner: &OWNER, fee_payer: &setup.vault };
    let witness = create_documents(setup, &creation)?;

    prepare_for_voter(setup, &documents, &[witness.as_witness(spec_address(&setup.vault))], &[])
}

/// The bunker's owner signs the text, and the caller co-signs with the new key that it generated.
#[test]
fn a_bunker_creates_an_account_whose_key_its_caller_generated() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, INITIATE).unwrap();
    publish_account_create(&mut setup).unwrap();
    setup.svm.airdrop(&setup.voter, SOL).unwrap();
    let account = Keypair::new();

    let creation =
        Creation { payer: &setup.voter, account: &account.pubkey(), owner: &OWNER, fee_payer: &relayer.pubkey() };
    let documents = create_documents(&setup, &creation).unwrap();
    let plan = prepare_for_voter(&setup, &documents, &[], &[]).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    assert_eq!(call.new_signers.iter().map(|new| new.address).collect::<Vec<_>>(), [spec_address(&account.pubkey())]);
    assert_eq!(call.new_signers[0].input, "account");

    let signature: [u8; 64] = owner.sign_message(call.text.as_bytes()).into();
    let transaction = bunker_call::signed_transaction(&call, &signature, &spec_address(&relayer.pubkey())).unwrap();
    let execute = transaction.instructions.last().unwrap();
    let signers = execute.accounts.iter().filter(|meta| meta.role.signer()).map(|meta| meta.address);
    let signers: std::collections::BTreeSet<_> = signers.map(|address| address.0).collect();
    assert_eq!(signers, [relayer.pubkey(), account.pubkey()].map(|key| key.to_bytes()).into());

    let unsigned = send(&mut setup.svm, &relayer, &transaction.instructions, &[&relayer]);
    assert!(unsigned.is_err());
    send(&mut setup.svm, &relayer, &transaction.instructions, &[&relayer, &account]).unwrap();

    let created = setup.svm.get_account(&account.pubkey()).unwrap();
    assert_eq!((created.lamports, created.owner), (LAMPORTS, OWNER));
}

/// The new account holds lamports before the plan, so a key that the caller generated may not be its
/// only key. The call is refused before the owner reads any text. The account stays a System account,
/// so Lighthouse's owner guard lets the simulation pass.
#[test]
fn a_bunker_refuses_a_new_signer_whose_account_exists() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, INITIATE).unwrap();
    publish_account_create(&mut setup).unwrap();
    setup.svm.airdrop(&setup.voter, SOL).unwrap();
    let account = Keypair::new();
    setup.svm.airdrop(&account.pubkey(), SOL).unwrap();

    let system = Address::default();
    let creation =
        Creation { payer: &setup.voter, account: &account.pubkey(), owner: &system, fee_payer: &relayer.pubkey() };
    let documents = create_documents(&setup, &creation).unwrap();
    let plan = prepare_for_voter(&setup, &documents, &[], &[]).unwrap();
    let refused = bunker_call(&mut setup, &plan, &owner).unwrap_err();
    assert!(refused.to_string().contains("`account` names an account that exists"), "{refused}");
}

/// The proposal names ephemeral signer 1 as the new account, and Squads signs for it while it
/// executes the transaction.
#[test]
fn a_member_proposes_and_executes_a_new_account_at_an_ephemeral_signer() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    publish_account_create(&mut setup).unwrap();
    let account = proposed_account(&setup).unwrap();

    let plan = propose_create(&setup, &member.pubkey(), &account).unwrap();
    assert!(plan.message.contains(&format!("create {account} with {LAMPORTS} lamports")), "{}", plan.message);
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();

    let approve = create_vote(&setup, Vote::Approve, &member.pubkey(), &account).unwrap();
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    let execute = create_vote(&setup, Vote::Execute, &member.pubkey(), &account).unwrap();
    send_plan(&mut setup.svm, &execute, &[&member]).unwrap();

    let created = setup.svm.get_account(&account).unwrap();
    assert_eq!((created.lamports, created.owner), (LAMPORTS, OWNER));
}

/// A new account that is not the transaction's ephemeral signer 1 has no key that Squads holds.
#[test]
fn the_builder_refuses_a_new_account_that_is_no_ephemeral_signer() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    publish_account_create(&mut setup).unwrap();

    let refused = propose_create(&setup, &member.pubkey(), &Keypair::new().pubkey()).unwrap_err();
    assert!(refused.to_string().contains("notEphemeralSigner"), "{refused}");
}

/// Someone funds the ephemeral signer before the proposal and again before the execution. The first
/// stored check moves those lamports to the vault, so the creation still runs.
#[test]
fn a_new_account_that_someone_funded_is_created_and_the_vault_keeps_the_lamports() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    publish_account_create(&mut setup).unwrap();
    let account = proposed_account(&setup).unwrap();
    setup.svm.airdrop(&account, SOL).unwrap();

    let plan = propose_create(&setup, &member.pubkey(), &account).unwrap();
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    let approve = create_vote(&setup, Vote::Approve, &member.pubkey(), &account).unwrap();
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    setup.svm.airdrop(&account, SOL).unwrap();
    let vault_before = setup.svm.get_balance(&setup.vault).unwrap();

    let execute = create_vote(&setup, Vote::Execute, &member.pubkey(), &account).unwrap();
    send_plan(&mut setup.svm, &execute, &[&member]).unwrap();

    let created = setup.svm.get_account(&account).unwrap();
    assert_eq!((created.lamports, created.owner), (LAMPORTS, OWNER));
    assert_eq!(setup.svm.get_balance(&setup.vault), Some(vault_before + 2 * SOL - LAMPORTS));
}
