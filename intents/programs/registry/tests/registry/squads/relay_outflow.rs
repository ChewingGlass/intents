//! The lamports that each shape of `RELAY_SHAPES` takes from the relayer that pays its fee. The
//! relayer's net loss is the fee and the rent of the accounts that the shape creates, less the rent
//! of the accounts that it closes and a relay fee that it receives. Kora's `max_allowed_lamports`
//! counts more: the fee and each System transfer or create that the fee payer funds, with no credit
//! for the intent scratch account that `end_intent` returns. Each measured count must stay under
//! [`KORA_CAP`]. `devnet/kora.toml` and `programs/tools/bunker-kora.toml` set that cap.
//!
//! The ring program's shapes are not measured here. Kora signs only a transaction that calls the
//! bunker program (`require_one_of_programs`), so it refuses them.

use std::collections::BTreeMap;

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_check_call::bunker::{
    CancelScope, MessageAge, MessageWindow, MlDsa44, OwnerSignature, RecentSlot, RelayFee, ScopeChange, ScopeMode,
    ScopeRule, Settings, TextSignature,
};
use sdp_intents_check_call::relay_payer::{misplaced_fee_payer, RELAY_SHAPES};
use sdp_intents_planner::Transaction;
use sdp_intents_program_testing::{send_transaction, system_outflow};
use sdp_intents_squads::VOTE;

use super::ml_dsa_44::{state, KeyOwner};
use super::*;
use crate::intents::spec_address;

/// The smallest multiple of [`CAP_STEP`] that holds the largest count of a measured shape. The
/// registration of an ML-DSA-44 key counts the most: the rent of its 21,864-byte key account, which
/// does not come back. Without it, the largest is the write of an ML-DSA-44 signature buffer.
const KORA_CAP: u64 = 154_000_000;
const CAP_STEP: u64 = 1_000_000;
const RELAY_FEE: u64 = 1_000_000;
/// The position of the owner's key account in an `open`, which grows by the bunker's entry.
const OPEN_OWNER_KEY: usize = 8;
const CLUSTER: &str = "mainnet";
const RENT_SYSVAR: Address = Address::from_str_const("SysvarRent111111111111111111111111111111111");
const SLOT_HASHES_SYSVAR: Address = Address::from_str_const("SysvarS1otHashes111111111111111111111111111");

/// What one relayed transaction cost its relayer.
#[derive(Debug)]
struct Measured {
    /// The relayer's lamports before, less its lamports after. A relay fee can make it negative.
    spent: i128,
    fee: u64,
    /// The lamports of the accounts that the transaction created, and the lamports that an `open`
    /// added to the owner's key account for the bunker's entry in its list.
    created_rent: u64,
    /// The lamports that the accounts which the transaction closed held before it.
    closed_rent: u64,
    /// The fee and each System transfer or create that the relayer funded, as Kora counts them.
    kora_count: u64,
}

/// Sends `transaction` with `relayer` as its fee payer, after the gateway's checks.
fn relay(svm: &mut LiteSVM, transaction: &Transaction, signers: &[&Keypair]) -> Result<Measured, Failure> {
    let relayer = transaction.fee_payer;
    let operations: Vec<&Instruction> =
        transaction.instructions.iter().filter(|instruction| !instruction.is_budget()).collect();
    if !RELAY_SHAPES.iter().any(|shape| shape.admits(&operations)) {
        return Err(failure("the gateway admits no such shape".to_owned()));
    }

    if let Some(at) = operations.iter().find_map(|instruction| misplaced_fee_payer(instruction, &relayer)) {
        return Err(failure(format!("the gateway refuses the fee payer at account {at}")));
    }

    let mut written: Vec<Address> = operations
        .iter()
        .flat_map(|instruction| &instruction.accounts)
        .filter(|meta| meta.role.writable() && meta.address != relayer)
        .map(|meta| solana(&meta.address))
        .collect();
    written.sort();
    written.dedup();
    let (absent, present): (Vec<Address>, Vec<Address>) =
        written.into_iter().partition(|address| lamports(svm, address) == 0);
    let held: Vec<(Address, u64)> = present.into_iter().map(|address| (address, lamports(svm, &address))).collect();
    let listing: Vec<(Address, u64)> = operations
        .iter()
        .filter(|instruction| {
            instruction.program == bunker_call::BUNKER_PROGRAM
                && instruction.data.starts_with(&sdp_intents_registry_client::instruction_discriminator("open"))
        })
        .filter_map(|open| open.accounts.get(OPEN_OWNER_KEY).map(|meta| solana(&meta.address)))
        .filter_map(|key| held.iter().find(|(address, _)| *address == key).copied())
        .collect();
    let before = lamports(svm, &solana(&relayer));

    let landed = send_transaction(svm, transaction, signers).map_err(|error| failure(format!("{error:?}")))?;
    svm.expire_blockhash();

    let outflow = system_outflow(transaction, &landed, &relayer).map_err(failure)?;
    let overflow = || failure("the lamports overflow".to_owned());
    Ok(Measured {
        spent: i128::from(before).checked_sub(i128::from(lamports(svm, &solana(&relayer)))).ok_or_else(overflow)?,
        fee: landed.fee,
        created_rent: absent
            .iter()
            .map(|address| lamports(svm, address))
            .chain(listing.iter().map(|(address, held)| lamports(svm, address).saturating_sub(*held)))
            .sum(),
        closed_rent: held.iter().filter(|(address, _)| lamports(svm, address) == 0).map(|(_, held)| held).sum(),
        kora_count: landed.fee.checked_add(outflow).ok_or_else(overflow)?,
    })
}

/// What one shape cost, and the kind of the owner whose bunker ran it.
struct Case {
    owner: &'static str,
    cost: Measured,
}

/// The cases of each shape, by its names as [`bunker_shapes`] writes them.
type Cases = BTreeMap<String, Vec<Case>>;

const ED25519: &str = "Ed25519";
const ML_DSA_44: &str = "ML-DSA-44";

fn record(cases: &mut Cases, shape: &str, owner: &'static str, cost: Measured) {
    cases.entry(shape.to_owned()).or_default().push(Case { owner, cost });
}

/// Sets the Rent sysvar to 6,960 lamports a byte, the most that a cluster charges. LiteSVM starts
/// at a lower step of SIMD-0437, and a cluster where that step is not active charges more.
fn charge_the_highest_rent(svm: &mut LiteSVM) -> Result<(), Failure> {
    let mut rent = svm.get_account(&RENT_SYSVAR).ok_or_else(|| failure("no rent sysvar".to_owned()))?;
    let threshold = rent.data.get(8..16).ok_or_else(|| failure("a short rent sysvar".to_owned()))?;
    let lamports_per_byte: u64 = match threshold == 2.0f64.to_le_bytes() {
        true => 3_480,
        false => 6_960,
    };
    let price = rent.data.get_mut(..8).ok_or_else(|| failure("a short rent sysvar".to_owned()))?;
    price.copy_from_slice(&lamports_per_byte.to_le_bytes());

    svm.set_account(RENT_SYSVAR, rent).map_err(|error| failure(format!("{error:?}")))
}

/// A multisig whose member is the vault of `owner`'s bunker, which is not open yet.
fn unopened(owner: &sdp_intents_spec::Address) -> Result<(Setup, Keypair), Failure> {
    let bunker = bunker_addresses(owner)?;
    let mut setup = setup(&solana(&bunker.vault()), VOTE)?;
    charge_the_highest_rent(&mut setup.svm)?;
    setup.svm.add_program(bunker::ID, BUNKER).map_err(|error| failure(format!("{error:?}")))?;
    let relayer = funded(&mut setup.svm, SOL)?;
    setup.svm.airdrop(&solana(&bunker.vault()), SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;

    Ok((setup, relayer))
}

fn signed_open(owner: &Keypair) -> Result<[u8; 64], Failure> {
    let text = open_text(&spec_address(&owner.pubkey()), CLUSTER)?;

    Ok(owner.sign_message(text.as_bytes()).into())
}

/// The approval of the stored transaction by the bunker's vault. The relayer pays only the fee, and
/// the vault is the rent payer, so the relayer's key stands in no slot where the gateway refuses it.
fn relayed_vote(setup: &Setup, relayer: &Keypair) -> Result<Plan, Failure> {
    let documents = vote_documents(setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey())?;
    let witness = witness_documents(setup, Transfer::Static, SOL)?;

    prepare_for_voter(
        setup,
        &documents.with_rent_payer(&setup.voter),
        &[witness.as_witness(spec_address(&setup.vault))],
        &[],
    )
}

/// The open and the wallet registration of `owner`'s bunker, which `payer` pays.
fn ed25519_opening(owner: &Keypair, payer: &Keypair, signature: &[u8; 64]) -> Result<Opening, Failure> {
    let open = bunker_call::SignedOpen {
        kind: bunker_call::OwnerKind::Ed25519,
        signature: bunker_call::TextSignature::ed25519_text(signature),
    };

    opening(&spec_address(&payer.pubkey()), &spec_address(&owner.pubkey()), open)
}

fn transaction(relayer: &Keypair, instructions: Vec<Instruction>) -> Transaction {
    Transaction {
        fee_payer: spec_address(&relayer.pubkey()),
        instructions,
        budget: sdp_intents_planner::Budget::MAXIMUM,
        priority_fee_lamports: 0,
    }
}

/// The owner's signed transaction of `call`, which `relayer` pays.
fn signed(call: &BunkerCall, owner: &Keypair, relayer: &Keypair) -> Result<Transaction, Failure> {
    let signature: [u8; 64] = owner.sign_message(call.text.as_bytes()).into();
    let owner_signature = bunker_call::TextSignature::ed25519_text(&signature);

    bunker_call::signed_transaction(call, &owner_signature, &spec_address(&relayer.pubkey())).map_err(failure)
}

struct OwnerTexts<'s> {
    setup: &'s Setup,
    owner: sdp_intents_spec::Address,
}

impl OwnerTexts<'_> {
    fn nonce(&self) -> Result<bunker_call::EpochNonce, Failure> {
        let bunker = bunker_addresses(&self.owner)?.bunker();
        let account = self.setup.svm.get_account(&solana(&bunker)).ok_or_else(|| failure("no bunker".to_owned()))?;
        let nonces = bunker_call::nonces(&account.data).ok_or_else(|| failure("no nonces".to_owned()))?;

        Ok(nonces.epoch_nonce())
    }

    fn window(&self) -> Result<MessageWindow, Failure> {
        let now = u64::try_from(self.setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp)
            .map_err(|error| failure(error.to_string()))?;

        let expires_at = now.checked_add(60).ok_or_else(|| failure("the clock overflows".to_owned()))?;

        MessageWindow::new(now, expires_at, now, MessageAge::DEFAULT).map_err(|error| failure(format!("{error:?}")))
    }

    fn settings(&self) -> Result<BunkerCall, Failure> {
        let settings = Settings {
            owner: &self.owner,
            addresses: bunker_addresses(&self.owner)?,
            owner_kind: bunker_call::OwnerKind::Ed25519,
            nonce: self.nonce()?,
            cluster: CLUSTER,
            window: self.window()?,
            maximum: MessageAge::DEFAULT,
        };

        bunker_call::settings_call(&settings).map_err(failure)
    }

    fn scope(&self) -> Result<BunkerCall, Failure> {
        let rent = self.setup.svm.get_account(&RENT_SYSVAR).ok_or_else(|| failure("no rent sysvar".to_owned()))?;
        let add = [ScopeRule::parse("org:chewing.glass").map_err(|error| failure(format!("{error:?}")))?];
        let change = ScopeChange {
            owner: &self.owner,
            addresses: bunker_addresses(&self.owner)?,
            owner_kind: bunker_call::OwnerKind::Ed25519,
            nonce: self.nonce()?,
            cluster: CLUSTER,
            window: self.window()?,
            add: &add,
            remove: &[],
            mode: ScopeMode::Scoped,
            entries: 0,
            rent_sysvar: &rent.data,
        };

        bunker_call::scope_call(&change).map_err(failure)
    }

    fn cancel(&self) -> Result<BunkerCall, Failure> {
        let scope = CancelScope::All(self.nonce()?);

        let addresses = bunker_addresses(&self.owner)?;

        bunker_call::cancel_call(&self.owner, bunker_call::OwnerKind::Ed25519, &addresses, CLUSTER, &scope)
            .map_err(failure)
    }
}

/// The bunker opens, then runs each owner text and a vote.
fn opened_shapes(cases: &mut Cases) -> Result<(), Failure> {
    let owner = Keypair::new();
    let (mut setup, relayer) = unopened(&spec_address(&owner.pubkey()))?;
    let opening = ed25519_opening(&owner, &relayer, &signed_open(&owner)?)?;
    let opened = relay(&mut setup.svm, &transaction(&relayer, opening.instructions), &[&relayer, &opening.create_key])?;
    record(cases, "open", ED25519, opened);

    let plan = relayed_vote(&setup, &relayer)?;
    let call = bunker_call(&mut setup, &plan, &owner)?;
    record(cases, "execute", ED25519, relay(&mut setup.svm, &signed(&call, &owner, &relayer)?, &[&relayer])?);

    let texts = OwnerTexts { setup: &setup, owner: spec_address(&owner.pubkey()) };
    let configure = signed(&texts.settings()?, &owner, &relayer)?;
    record(cases, "configure", ED25519, relay(&mut setup.svm, &configure, &[&relayer])?);

    let texts = OwnerTexts { setup: &setup, owner: spec_address(&owner.pubkey()) };
    let scope = signed(&texts.scope()?, &owner, &relayer)?;
    record(cases, "scope", ED25519, relay(&mut setup.svm, &scope, &[&relayer])?);

    let texts = OwnerTexts { setup: &setup, owner: spec_address(&owner.pubkey()) };
    let cancel = signed(&texts.cancel()?, &owner, &relayer)?;
    record(cases, "cancel", ED25519, relay(&mut setup.svm, &cancel, &[&relayer])?);

    Ok(())
}

/// The open and a vote in one transaction, which pays the relayer its relay fee. The bunker's first
/// nonces come from the newest slot hash, so the vote's text names them before the bunker opens.
fn open_with_execute(cases: &mut Cases) -> Result<(), Failure> {
    let owner = Keypair::new();
    let (setup, relayer) = unopened(&spec_address(&owner.pubkey()))?;
    let owner_address = spec_address(&owner.pubkey());
    let addresses = bunker_addresses(&owner_address)?;
    let slot_hashes = setup.svm.get_account(&SLOT_HASHES_SYSVAR).ok_or_else(|| failure("no slot hashes".to_owned()))?;
    let newest = RecentSlot::newest(&slot_hashes.data).ok_or_else(|| failure("no slot hash".to_owned()))?;

    let plan = relayed_vote(&setup, &relayer)?;
    let state = BunkerState {
        owner: &owner_address,
        addresses,
        owner_kind: bunker_call::OwnerKind::Ed25519,
        nonces: Some(bunker_call::BunkerNonces::opened(&addresses.bunker(), &newest.hash)),
        lane: bunker_call::Lane::L0,
        cluster: CLUSTER,
        issued_at: u64::try_from(setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp)
            .map_err(|error| failure(error.to_string()))?,
        maximum: MessageAge::DEFAULT,
    };
    let fee = RelayFee {
        mint: sdp_intents_spec::Address([0; 32]),
        amount: core::num::NonZeroU64::new(RELAY_FEE).ok_or_else(|| failure("no fee".to_owned()))?,
        recipient: spec_address(&relayer.pubkey()),
    };
    let call = BunkerCall::from_plan_with_fee(&plan, &state, Some(&fee), None).map_err(failure)?;
    let execute = signed(&call, &owner, &relayer)?;

    let opening = ed25519_opening(&owner, &relayer, &signed_open(&owner)?)?;
    let open = opening.instructions.into_iter().next();
    let instructions = open.into_iter().chain(execute.instructions).collect();
    let transaction = Transaction { instructions, ..execute };
    let mut setup = setup;
    let opened = relay(&mut setup.svm, &transaction, &[&relayer, &opening.create_key])?;
    record(cases, "open, execute", ED25519, opened);

    Ok(())
}

/// An ML-DSA-44 owner's key registration and open, and a vote whose signature goes through the
/// relayer's signature buffer. The relayer then writes its buffer again and closes it.
fn post_quantum_shapes(cases: &mut Cases) -> Result<(), Failure> {
    let owner = KeyOwner::new();
    let (mut setup, relayer) = unopened(&owner.owner())?;
    let relayer_address = spec_address(&relayer.pubkey());
    let registration =
        bunker_call::register_key_transaction::<MlDsa44>(relayer_address, owner.public_key()).map_err(failure)?;
    let registered = relay(&mut setup.svm, &registration, &[&relayer])?;
    record(cases, "register_key, register_key, register_key", ML_DSA_44, registered);

    let open_signature = owner.sign(&open_text(&owner.owner(), CLUSTER)?)?;
    let open = bunker_call::SignedOpen {
        kind: bunker_call::OwnerKind::MlDsa44,
        signature: TextSignature::of_text(OwnerSignature::new(bunker::OWNER_ML_DSA_44, &open_signature)),
    };
    let opening = opening(&relayer_address, &owner.owner(), open)?;
    let opened = relay(&mut setup.svm, &transaction(&relayer, opening.instructions), &[&relayer, &opening.create_key])?;
    record(cases, "open", ML_DSA_44, opened);

    let plan = relayed_vote(&setup, &relayer)?;
    let call = BunkerCall::from_plan(&plan, &state(&setup, &owner.owner())?).map_err(failure)?;
    let vote_signature = owner.sign(&call.text)?;
    let signed = TextSignature::of_text(OwnerSignature::new(bunker::OWNER_ML_DSA_44, &vote_signature));
    let buffered = bunker_call::buffered_transactions(&call, &signed, &relayer_address).map_err(failure)?;
    let write = buffered.signature_buffer.as_ref().ok_or_else(|| failure("the execute reads no buffer".to_owned()))?;
    record(cases, "write_signature_buffer", ML_DSA_44, relay(&mut setup.svm, write, &[&relayer])?);
    record(cases, "execute", ML_DSA_44, relay(&mut setup.svm, &buffered.execute, &[&relayer])?);

    let bunker = bunker_addresses(&owner.owner())?.bunker();
    let unread = OwnerSignature::new(bunker::OWNER_ML_DSA_44, &vote_signature);
    let rewrite = bunker_call::signature_buffer_transaction(&relayer_address, &bunker, unread).map_err(failure)?;
    record(cases, "write_signature_buffer", ML_DSA_44, relay(&mut setup.svm, &rewrite, &[&relayer])?);
    let close = bunker_call::close_signature_buffer(&relayer_address, &bunker).map_err(failure)?;
    let closed = relay(&mut setup.svm, &transaction(&relayer, vec![close]), &[&relayer])?;
    record(cases, "close_signature_buffer", ML_DSA_44, closed);

    Ok(())
}

/// Every combination of steps of the bunker's shapes.
fn bunker_shapes() -> Vec<String> {
    RELAY_SHAPES
        .iter()
        .filter(|shape| shape.program == bunker_call::BUNKER_PROGRAM)
        .flat_map(|shape| {
            shape.steps.iter().fold(vec![String::new()], |shapes, names| {
                shapes
                    .iter()
                    .flat_map(|shape| {
                        names.iter().map(move |name| match shape.is_empty() {
                            true => (*name).to_owned(),
                            false => format!("{shape}, {name}"),
                        })
                    })
                    .collect()
            })
        })
        .collect()
}

#[test]
#[allow(clippy::print_stdout, reason = "the test reports the count that each shape needs")]
fn each_relayed_shape_costs_the_relayer_only_its_fee_and_the_rent_it_names() {
    let mut cases = Cases::new();
    opened_shapes(&mut cases).unwrap();
    open_with_execute(&mut cases).unwrap();
    post_quantum_shapes(&mut cases).unwrap();

    let mut shapes = bunker_shapes();
    shapes.sort();
    assert_eq!(cases.keys().cloned().collect::<Vec<_>>(), shapes, "a relayed shape has no measurement");

    let each_case = || cases.iter().flat_map(|(shape, cases)| cases.iter().map(move |case| (shape, case)));
    for (shape, Case { owner, cost }) in each_case() {
        println!("MEASURE relay {shape} ({owner}): {cost:?}");
        let relay_fee = match shape.as_str() {
            "open, execute" => i128::from(RELAY_FEE),
            _ => 0,
        };
        let net = i128::from(cost.fee) + i128::from(cost.created_rent) - i128::from(cost.closed_rent) - relay_fee;
        assert_eq!(cost.spent, net, "{shape} ({owner})");
        assert!(cost.kora_count <= KORA_CAP, "{shape} ({owner}) counts {} lamports", cost.kora_count);
    }

    let largest_of = |registration: bool| {
        each_case()
            .filter(|(shape, _)| shape.starts_with("register_key") == registration)
            .map(|(_, case)| case.cost.kora_count)
            .max()
            .unwrap_or_default()
    };
    let largest = largest_of(true).max(largest_of(false));
    println!(
        "MEASURE relay: the largest Kora count is {largest} lamports, and {} without the key registration",
        largest_of(false)
    );
    assert_eq!(KORA_CAP, largest.div_ceil(CAP_STEP) * CAP_STEP, "the cap is not the smallest step that fits");
}
