//! The lamports that each shape of `RELAY_SHAPES` takes from the relayer that pays its fee. The
//! relayer's net loss is the fee and the rent of the accounts that the shape creates, less a relay
//! fee that it receives. Kora's `max_allowed_lamports` counts more: the fee and each System
//! transfer or create that the fee payer funds, with no credit for the intent scratch account that
//! `end_intent` returns. Each measured count must stay under [`KORA_CAP`].
//!
//! The ring program's shapes are not measured here. Kora signs only a transaction that calls the
//! bunker program (`require_one_of_programs`), so it refuses them.

use std::collections::BTreeMap;

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_check_call::bunker::{
    CancelScope, MessageAge, MessageWindow, RecentSlot, RelayFee, ScopeChange, ScopeMode, ScopeRule, Settings,
};
use sdp_intents_check_call::relay_payer::{misplaced_fee_payer, RELAY_SHAPES};
use sdp_intents_planner::Transaction;
use sdp_intents_program_testing::{send_transaction, system_outflow};
use sdp_intents_squads::VOTE;

use super::*;
use crate::intents::spec_address;

/// The smallest multiple of [`CAP_STEP`] that holds the largest count of a measured shape. An open
/// with an execute counts the most: the fee, the rent of the bunker and of its book, and the rent
/// of the vote's scratch account. A text longer than the vote's needs a larger scratch account.
const KORA_CAP: u64 = 8_000_000;
const CAP_STEP: u64 = 1_000_000;
const RELAY_FEE: u64 = 1_000_000;
const CLUSTER: &str = "mainnet";
const RENT_SYSVAR: Address = Address::from_str_const("SysvarRent111111111111111111111111111111111");
const SLOT_HASHES_SYSVAR: Address = Address::from_str_const("SysvarS1otHashes111111111111111111111111111");

/// What one relayed transaction cost its relayer.
#[derive(Debug)]
struct Measured {
    /// The relayer's lamports before, less its lamports after. A relay fee can make it negative.
    spent: i128,
    fee: u64,
    /// The lamports of the accounts that the transaction created.
    created_rent: u64,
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
    let absent: Vec<Address> = written.into_iter().filter(|address| lamports(svm, address) == 0).collect();
    let before = lamports(svm, &solana(&relayer));

    let landed = send_transaction(svm, transaction, signers).map_err(|error| failure(format!("{error:?}")))?;
    svm.expire_blockhash();

    let outflow = system_outflow(transaction, &landed, &relayer).map_err(failure)?;
    let overflow = || failure("the lamports overflow".to_owned());
    Ok(Measured {
        spent: i128::from(before).checked_sub(i128::from(lamports(svm, &solana(&relayer)))).ok_or_else(overflow)?,
        fee: landed.fee,
        created_rent: absent.iter().map(|address| lamports(svm, address)).sum(),
        kora_count: landed.fee.checked_add(outflow).ok_or_else(overflow)?,
    })
}

/// A multisig whose member is the vault of `owner`'s bunker, which is not open yet.
fn unopened(owner: &Keypair) -> Result<(Setup, Keypair), Failure> {
    let bunker = bunker_call::addresses(&spec_address(&owner.pubkey())).map_err(failure)?;
    let mut setup = setup(&solana(&bunker.vault), VOTE)?;
    setup.svm.add_program(bunker::ID, BUNKER).map_err(|error| failure(format!("{error:?}")))?;
    let relayer = funded(&mut setup.svm, SOL)?;
    setup.svm.airdrop(&solana(&bunker.vault), SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;

    Ok((setup, relayer))
}

fn signed_open(owner: &Keypair) -> Result<[u8; 64], Failure> {
    let text = bunker_call::open_text(&spec_address(&owner.pubkey()), CLUSTER).map_err(failure)?;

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
fn opening(owner: &Keypair, payer: &Keypair, signature: &[u8; 64]) -> Result<Vec<Instruction>, Failure> {
    let open = bunker_call::SignedOpen {
        kind: bunker_call::OwnerKind::Ed25519,
        signature: bunker_call::TextSignature::ed25519_text(signature),
    };

    bunker_call::wallet_registration(&spec_address(&payer.pubkey()), &spec_address(&owner.pubkey()), Some(&open))
        .map_err(failure)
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
        let bunker = bunker_call::addresses(&self.owner).map_err(failure)?.bunker;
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

        bunker_call::cancel_call(&self.owner, bunker_call::OwnerKind::Ed25519, CLUSTER, &scope).map_err(failure)
    }
}

/// The bunker opens and registers, then runs each owner text and a vote.
fn opened_shapes(measured: &mut BTreeMap<String, Measured>) -> Result<(), Failure> {
    let owner = Keypair::new();
    let (mut setup, relayer) = unopened(&owner)?;
    let opening = transaction(&relayer, opening(&owner, &relayer, &signed_open(&owner)?)?);
    measured.insert("open, register_wallet".into(), relay(&mut setup.svm, &opening, &[&relayer])?);

    let plan = relayed_vote(&setup, &relayer)?;
    let call = bunker_call(&mut setup, &plan, &owner)?;
    measured.insert("execute".into(), relay(&mut setup.svm, &signed(&call, &owner, &relayer)?, &[&relayer])?);

    let texts = OwnerTexts { setup: &setup, owner: spec_address(&owner.pubkey()) };
    let configure = signed(&texts.settings()?, &owner, &relayer)?;
    measured.insert("configure".into(), relay(&mut setup.svm, &configure, &[&relayer])?);

    let texts = OwnerTexts { setup: &setup, owner: spec_address(&owner.pubkey()) };
    let scope = signed(&texts.scope()?, &owner, &relayer)?;
    measured.insert("scope".into(), relay(&mut setup.svm, &scope, &[&relayer])?);

    let texts = OwnerTexts { setup: &setup, owner: spec_address(&owner.pubkey()) };
    let cancel = signed(&texts.cancel()?, &owner, &relayer)?;
    measured.insert("cancel".into(), relay(&mut setup.svm, &cancel, &[&relayer])?);

    Ok(())
}

/// The open and a vote in one transaction, which pays the relayer its relay fee. The bunker's first
/// nonces come from the newest slot hash, so the vote's text names them before the bunker opens.
fn open_with_execute(measured: &mut BTreeMap<String, Measured>) -> Result<(), Failure> {
    let owner = Keypair::new();
    let (setup, relayer) = unopened(&owner)?;
    let owner_address = spec_address(&owner.pubkey());
    let bunker = bunker_call::addresses(&owner_address).map_err(failure)?.bunker;
    let slot_hashes = setup.svm.get_account(&SLOT_HASHES_SYSVAR).ok_or_else(|| failure("no slot hashes".to_owned()))?;
    let newest = RecentSlot::newest(&slot_hashes.data).ok_or_else(|| failure("no slot hash".to_owned()))?;

    let plan = relayed_vote(&setup, &relayer)?;
    let state = BunkerState {
        owner: &owner_address,
        owner_kind: bunker_call::OwnerKind::Ed25519,
        nonces: Some(bunker_call::BunkerNonces::opened(&bunker, &newest.hash)),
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

    let open = opening(&owner, &relayer, &signed_open(&owner)?)?.into_iter().next();
    let instructions = open.into_iter().chain(execute.instructions).collect();
    let transaction = Transaction { instructions, ..execute };
    let mut setup = setup;
    measured.insert("open, execute".into(), relay(&mut setup.svm, &transaction, &[&relayer])?);

    Ok(())
}

/// The owner's own wallet opens the bunker, and the relayer registers it.
fn registration_alone(measured: &mut BTreeMap<String, Measured>) -> Result<(), Failure> {
    let owner = Keypair::new();
    let (mut setup, relayer) = unopened(&owner)?;
    let wallet = funded(&mut setup.svm, SOL)?;
    let [open, register] = <[Instruction; 2]>::try_from(opening(&owner, &wallet, &signed_open(&owner)?)?)
        .map_err(|_| failure("no open and registration".to_owned()))?;
    send(&mut setup.svm, &wallet, &[open], &[&wallet])?;

    let mut register = register;
    let payer = register.accounts.first_mut().ok_or_else(|| failure("no payer".to_owned()))?;
    payer.address = spec_address(&relayer.pubkey());
    let registration = transaction(&relayer, vec![register]);
    measured.insert("register_wallet".into(), relay(&mut setup.svm, &registration, &[&relayer])?);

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
    let mut measured = BTreeMap::new();
    opened_shapes(&mut measured).unwrap();
    open_with_execute(&mut measured).unwrap();
    registration_alone(&mut measured).unwrap();

    let mut shapes = bunker_shapes();
    shapes.sort();
    assert_eq!(measured.keys().cloned().collect::<Vec<_>>(), shapes, "a relayed shape has no measurement");

    for (shape, cost) in &measured {
        println!("MEASURE relay {shape}: {cost:?}");
        let relay_fee = match shape.as_str() {
            "open, execute" => i128::from(RELAY_FEE),
            _ => 0,
        };
        assert_eq!(cost.spent, i128::from(cost.fee) + i128::from(cost.created_rent) - relay_fee, "{shape}");
        assert!(cost.kora_count <= KORA_CAP, "{shape} counts {} lamports", cost.kora_count);
    }

    let largest = measured.values().map(|cost| cost.kora_count).max().unwrap_or_default();
    println!("MEASURE relay: the largest Kora count is {largest} lamports");
    assert_eq!(KORA_CAP, largest.div_ceil(CAP_STEP) * CAP_STEP, "the cap is not the smallest step that fits");
}
