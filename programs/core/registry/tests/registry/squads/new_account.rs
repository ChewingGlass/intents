//! An intent whose signer input names a new account (`DESIGN.md`, 4.5). A Vector wallet's caller
//! generates the key and co-signs the outer transaction. A Squads proposal names the transaction's
//! ephemeral signer 0, which Squads signs for while it executes the transaction.

use anchor_lang::solana_program::instruction::Instruction as SolanaInstruction;
use anchor_v2_testing::{Keypair, Signer};
use intents_check_call::vector::{
    bind_message, CallError, HeldSignature, ReviewedVector, SignatureSlot, SignedVector, SlotAccount, VectorPrograms,
    VectorTerms, VectorTransaction, VectorWallet,
};
use intents_message::{MessageVersion, WireMessage};
use intents_planner::Transaction;
use intents_program_testing::send_v1_transaction;
use intents_squads::{ephemeral_signer_address, transaction_address, ALL_PERMISSIONS};
use intents_vector_text::Cluster;
use intents_vector_text::MessageAge;
use registry::RegistryError;

use super::checked::failed_in;
use super::*;
use crate::svm::{send, send_plan};
use crate::vector as fixture;

/// A transfer to the new account, then an assign of it to `owner`. Both need the new account's
/// signature, and neither fails when the account holds lamports already.
pub(super) const ACCOUNT_CREATE: &str = r#"{
  "spec": "intents@1",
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
  "display": "Create {inputs.account} with {inputs.lamports} lamports, owned by {inputs.owner}",
  "postConditions": [
    { "outflow": { "from": "{inputs.payer}", "mint": "{outputs.sol}", "max": "{inputs.lamports}" } },
    { "noOtherOutflows": { "from": "{inputs.payer}" } }
  ]
}"#;

pub(super) const SYSTEM_ACCOUNT_CREATE: &str = r#"{
  "spec": "intents@1",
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
    { "invokesOnly": ["11111111111111111111111111111111"] }
  ]
}"#;

pub(super) const LAMPORTS: u64 = 1_000_000;
/// Any program: the new account holds no data, so its owner reads nothing.
pub(super) const OWNER: Address = Address::new_from_array([7; 32]);

/// Publishes `account.create` with its System implementation, approved.
pub(super) fn publish_account_create(setup: &mut Setup) -> Result<(), Failure> {
    let mut catalog = catalog(&setup.organization);
    let interface = catalog.compile_interface(ACCOUNT_CREATE).map_err(report)?.bytes.clone();
    let implementation = catalog.compile_implementation(SYSTEM_ACCOUNT_CREATE).map_err(report)?.bytes.clone();
    let interface = Named { name: "account.create", document: &interface };
    let implementation = Named { name: "system.account.create", document: &implementation };

    setup.organization.publish_approved(&mut setup.svm, &interface, &implementation)
}

pub(super) fn account_inputs(payer: &Address, account: &Address, owner: &Address) -> String {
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
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/account.create@^1",
              "implementation": "chewing.glass/system.account.create@^1", "inputs": {} }}"#,
        account_inputs(creation.payer, creation.account, creation.owner)
    );
    let fee_payer = creation.fee_payer;

    compile(&setup.organization, ACCOUNT_CREATE, SYSTEM_ACCOUNT_CREATE, &intent, fee_payer)
}

/// The proposal of `account.create` from the vault, of the new account at `account`.
fn propose_create(setup: &Setup, member: &Address, account: &Address) -> Result<Plan, Failure> {
    propose_create_at(setup, member, account, NEXT_INDEX)
}

fn propose_create_at(setup: &Setup, member: &Address, account: &Address, index: u64) -> Result<Plan, Failure> {
    let inputs = account_inputs(&setup.vault, account, &OWNER);
    let transaction = stated_text("account.create", "system.account.create", &inputs);
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(ACCOUNT_CREATE).map_err(report)?;
    catalog.compile_implementation(SYSTEM_ACCOUNT_CREATE).map_err(report)?;

    propose(setup, catalog, &transaction, member, &ProposalOptions::at(index))
}

/// The ephemeral signer 0 of the proposal's transaction.
fn proposed_account(setup: &Setup) -> Result<Address, Failure> {
    ephemeral_signer(setup, NEXT_INDEX)
}

pub(super) fn ephemeral_signer(setup: &Setup, index: u64) -> Result<Address, Failure> {
    let transaction = transaction_address(&spec_address(&setup.multisig), index).map_err(failure)?;

    Ok(solana(&ephemeral_signer_address(&transaction, 0).map_err(failure)?))
}

/// The programs of the wallet of `setup`, with its verifier at its test address.
fn programs(setup: &fixture::Setup) -> VectorPrograms {
    let local = VectorPrograms::for_cluster(Cluster::Localnet);

    match setup.verifier == crate::vector::MLDSA44_VERIFIER {
        true => VectorPrograms { mldsa44: spec_address(&setup.verifier), ..local },
        false => VectorPrograms { ed25519: spec_address(&setup.verifier), ..local },
    }
}

/// The Vector transaction of `plan` from the wallet of `setup`, with no relay fee.
fn vector_call(setup: &fixture::Setup, plan: &Plan) -> Result<VectorTransaction, CallError> {
    vector_call_in(setup, plan, SignatureSlot::Inline)
}

/// [`vector_call`] with the owner's signature in `signature`.
fn vector_call_in(
    setup: &fixture::Setup,
    plan: &Plan,
    signature: SignatureSlot,
) -> Result<VectorTransaction, CallError> {
    let programs = programs(setup);
    let vector = setup.wallet.address();
    let account = setup.svm.get_account(&vector).ok_or("missing Vector account")?;
    let wallet = VectorWallet::read(programs, spec_address(&vector), spec_address(&account.owner), &account.data)?;
    let now = u64::try_from(setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp).map_err(|_| "no clock")?;
    let terms = VectorTerms {
        cluster: Cluster::Localnet,
        signature,
        issued_at: fixture::NOW,
        now,
        maximum_age: MessageAge::DEFAULT,
        relay_fee: None,
        lane: None,
    };

    VectorTransaction::execute(plan, &wallet, &terms)
}

/// The instructions of `call` with the owner's signature of its text, bound to their message. The
/// budget is the one that `submit` sets for a transaction that no relay sends.
fn signed_instructions(setup: &fixture::Setup, call: &VectorTransaction) -> Result<Vec<SolanaInstruction>, Failure> {
    let signature: [u8; 64] = setup.owner.sign_message(call.text.signed.as_bytes()).into();
    let mut transaction = call.signed_transaction(&signature).map_err(failure)?;
    transaction.budget = intents_planner::Budget::MAXIMUM;
    let verifier =
        transaction.instructions.first().map(|verify| verify.program).ok_or_else(|| failure("no Verify".into()))?;
    let compiled = |transaction: &Transaction| {
        WireMessage::compile(transaction, setup.svm.latest_blockhash(), MessageVersion::Legacy, &[])
            .and_then(|message| message.decode(&[]))
            .map_err(|error| failure(error.to_string()))
    };
    let provisional = compiled(&transaction)?;
    bind_message(&mut transaction, &provisional, &verifier, &call.nonce).map_err(failure)?;

    Ok(compiled(&transaction)?.instructions.iter().map(intents_message::solana_instruction).collect())
}

/// A Vector member whose system wallet pays `account.create` of `account`, and the plan of it.
fn vector_creation(account: &Address) -> Result<(Member, Plan), Failure> {
    vector_creation_of(account, Scoping::Open)
}

fn vector_creation_of(account: &Address, scoping: Scoping) -> Result<(Member, Plan), Failure> {
    let mut member = Member::new(scoping)?;
    publish_account_create(&mut member.squads)?;
    let fee_payer = member.payer().pubkey();
    let voter = member.squads.voter;
    let creation = Creation { payer: &voter, account, owner: &OWNER, fee_payer: &fee_payer };
    let documents = create_documents(&member.squads, &creation)?;
    let plan = prepare_for_voter(&member.squads, &documents, &[])?;

    Ok((member, plan))
}

/// The owner signs the text, and the caller co-signs with the new key that it generated.
#[test]
fn a_vector_wallet_creates_an_account_whose_key_its_caller_generated() {
    let account = Keypair::new();
    let (mut member, plan) = vector_creation(&account.pubkey()).unwrap();
    let fee_payer = member.payer();

    member.with_wallet(|wallet| {
        let setup = wallet.setup();
        let call = vector_call(setup, &plan).unwrap();
        assert_eq!(call.new_signers, [spec_address(&account.pubkey())]);
        let instructions = signed_instructions(setup, &call).unwrap();

        assert!(send(&mut setup.svm, &instructions, &[&fee_payer]).is_err());
        send(&mut setup.svm, &instructions, &[&fee_payer, &account]).unwrap();
    });

    let created = member.squads.svm.get_account(&account.pubkey()).unwrap();
    assert_eq!((created.lamports, created.owner), (LAMPORTS, OWNER));
}

/// The transaction that `submit` builds for an ML-DSA-44 owner's `call`, bound to its v1 message.
/// An inline call holds the signature after the `Verify` data. A buffered call reads it from the
/// buffer of the fee payer, which the member opened, and the fee payer writes it there.
fn mldsa44_submitted(
    setup: &mut fixture::Setup,
    call: &VectorTransaction,
    signature: &[u8],
) -> Result<Transaction, Failure> {
    let mut transaction = call.signed_transaction(signature).map_err(failure)?;
    transaction.budget = intents_planner::Budget::MAXIMUM;
    if let SignatureSlot::Buffer { writer } = call.signature {
        let buffer = Address::find_program_address(&[b"signature", writer.0.as_ref()], &setup.verifier).0;
        crate::vector::write_signature(setup, buffer, signature)?;
    }

    let decoded = |transaction: &Transaction| {
        WireMessage::compile(transaction, setup.svm.latest_blockhash(), MessageVersion::V1, &[])
            .and_then(|message| message.decode(&[]))
            .map_err(|error| failure(error.to_string()))
    };
    let provisional = decoded(&transaction)?;
    bind_message(&mut transaction, &provisional, &spec_address(&setup.verifier), &call.nonce).map_err(failure)?;

    decoded(&transaction)
}

/// The approval that a generated key needs: the submitted transaction has the reviewed form of the
/// unsigned message that `prepare` answers, and the owner's signature is where the verifier reads it.
fn assert_approved(
    setup: &fixture::Setup,
    call: &VectorTransaction,
    submitted: &Transaction,
    signature: &[u8],
) -> Result<(), Failure> {
    let address = spec_address(&setup.wallet.address());
    let vector = setup.svm.get_account(&setup.wallet.address()).ok_or_else(|| failure("no Vector account".into()))?;
    let wallet =
        VectorWallet::read(programs(setup), address, spec_address(&vector.owner), &vector.data).map_err(failure)?;
    let slot = HeldSignature::buffer_slot(submitted).and_then(|address| setup.svm.get_account(&solana(&address)));
    let slot = slot.as_ref().map(|account| SlotAccount { owner: spec_address(&account.owner), data: &account.data });
    let held = HeldSignature::locate(&wallet, submitted, slot).map_err(|error| failure(error.to_string()))?;
    let signed = SignedVector::split(submitted, &held).map_err(|error| failure(error.to_string()))?;
    let unsigned = WireMessage::compile(&call.transaction, Default::default(), MessageVersion::V1, &[])
        .and_then(|message| message.decode(&[]))
        .map_err(|error| failure(error.to_string()))?;
    let reviewed = ReviewedVector::of_unsigned(&unsigned).map_err(|error| failure(error.to_string()))?;

    assert_eq!(held.buffer().is_some(), call.signature != SignatureSlot::Inline);
    assert_eq!(signed.reviewed, reviewed);
    assert_eq!(signed.signature, signature);

    Ok(())
}

/// An ML-DSA-44 owner signs the text, and the caller co-signs with the new key that it generated. The
/// signature is inline in `Verify`, or in the signature buffer of its writer.
#[test]
fn an_ml_dsa_44_wallet_creates_an_account_whose_key_its_caller_generated() {
    for buffered in [false, true] {
        let account = Keypair::new();
        let (mut member, plan) = vector_creation_of(&account.pubkey(), Scoping::MlDsa44).unwrap();
        let fee_payer = member.payer();
        let slot = match buffered {
            true => SignatureSlot::Buffer { writer: spec_address(&fee_payer.pubkey()) },
            false => SignatureSlot::Inline,
        };

        member.with_wallet(|wallet| {
            let setup = wallet.setup();
            let call = vector_call_in(setup, &plan, slot).unwrap();
            assert_eq!(call.new_signers, [spec_address(&account.pubkey())]);
            let signature = crate::vector::mldsa44::signature(super::vector_member::ML_SEED, &call.text.signed);
            let submitted = mldsa44_submitted(setup, &call, &signature).unwrap();
            assert_approved(setup, &call, &submitted, &signature).unwrap();

            let bytes =
                WireMessage::compile(&submitted, setup.svm.latest_blockhash(), MessageVersion::V1, &[]).unwrap();
            assert!(send_v1_transaction(&mut setup.svm, &submitted, &[&fee_payer]).is_err());
            let landed = send_v1_transaction(&mut setup.svm, &submitted, &[&fee_payer, &account]).unwrap();
            println!(
                "ML-DSA-44 co-signed account creation, buffered {buffered}: {} CU, {} bytes",
                landed.compute_units_consumed,
                bytes.signed_len()
            );
        });

        let created = member.squads.svm.get_account(&account.pubkey()).unwrap();
        assert_eq!((created.lamports, created.owner), (LAMPORTS, OWNER));
    }
}

/// The new account holds lamports before the plan, so a key that the caller generated may not be its
/// only key. The call is refused before the owner reads any text.
#[test]
fn a_vector_call_refuses_a_new_signer_whose_account_exists() {
    let account = Keypair::new();
    let mut member = Member::new(Scoping::Open).unwrap();
    publish_account_create(&mut member.squads).unwrap();
    member.squads.svm.airdrop(&account.pubkey(), SOL).unwrap();
    let fee_payer = member.payer().pubkey();
    let voter = member.squads.voter;
    let system = Address::default();
    let creation = Creation { payer: &voter, account: &account.pubkey(), owner: &system, fee_payer: &fee_payer };
    let documents = create_documents(&member.squads, &creation).unwrap();
    let plan = prepare_for_voter(&member.squads, &documents, &[]).unwrap();

    let refused = member.with_wallet(|wallet| vector_call(wallet.setup(), &plan)).unwrap_err();
    assert!(refused.to_string().contains("`account` names an account that exists"), "{refused}");
}

/// A planned instruction other than the plan's `execute` has no place in the Vector transaction.
#[test]
fn a_vector_call_refuses_an_instruction_that_it_cannot_place() {
    let account = Keypair::new();
    let (mut member, mut plan) = vector_creation(&account.pubkey()).unwrap();
    let extra = Instruction { program: intents_spec::Address::default(), accounts: Vec::new(), data: vec![] };
    plan.transaction.instructions.push(extra);

    let refused = member.with_wallet(|wallet| vector_call(wallet.setup(), &plan)).unwrap_err();
    assert!(refused.to_string().contains("the plan is not one execute"), "{refused}");
}

/// The proposal names ephemeral signer 0 as the new account, and Squads signs for it while it
/// executes the transaction.
#[test]
fn a_member_proposes_and_executes_a_new_account_at_an_ephemeral_signer() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    publish_account_create(&mut setup).unwrap();
    let account = proposed_account(&setup).unwrap();

    let plan = propose_create(&setup, &member.pubkey(), &account).unwrap();
    assert!(plan.message.contains(&format!("create {account} with {LAMPORTS} lamports")), "{}", plan.message);
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();

    let approve = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    let execute = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &execute, &[&member]).unwrap();

    let created = setup.svm.get_account(&account).unwrap();
    assert_eq!((created.lamports, created.owner), (LAMPORTS, OWNER));
}

/// A new account that is not the transaction's ephemeral signer 0 has no key that Squads holds.
#[test]
fn the_builder_refuses_a_new_account_that_is_no_ephemeral_signer() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    publish_account_create(&mut setup).unwrap();

    let refused = propose_create(&setup, &member.pubkey(), &Keypair::new().pubkey()).unwrap_err();
    assert!(refused.to_string().contains("notEphemeralSigner"), "{refused}");
}

/// Someone funds the ephemeral signer after the proposal. The registry then takes it for a wallet,
/// and the stored `execute` names no scope of it. The execution fails and the vault keeps its SOL.
/// A second proposal has another ephemeral signer, and it runs.
#[test]
fn a_new_account_that_someone_funded_is_created_by_a_second_proposal() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    publish_account_create(&mut setup).unwrap();
    let account = proposed_account(&setup).unwrap();
    let plan = propose_create(&setup, &member.pubkey(), &account).unwrap();
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    let approve = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    let execute = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey()).unwrap();
    setup.svm.airdrop(&account, SOL).unwrap();
    let vault_before = setup.svm.get_balance(&setup.vault);

    let failed = send_plan(&mut setup.svm, &execute, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::ScopeMissing) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(setup.svm.get_balance(&setup.vault), vault_before);

    let index = NEXT_INDEX + 1;
    let account = ephemeral_signer(&setup, index).unwrap();
    let second = propose_create_at(&setup, &member.pubkey(), &account, index).unwrap();
    send_plan(&mut setup.svm, &second, &[&member]).unwrap();

    for vote in [Vote::Approve, Vote::Execute] {
        let plan = vote_plan(&setup, vote, index, &member.pubkey()).unwrap();
        send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    }

    let created = setup.svm.get_account(&account).unwrap();
    assert_eq!((created.lamports, created.owner), (LAMPORTS, OWNER));
}
