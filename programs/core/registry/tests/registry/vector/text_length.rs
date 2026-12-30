#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the helpers panic like the tests that call them"
)]

use core::num::NonZeroU64;

use super::*;

const SYSTEM_TRANSFER: &str = "system.token.transfer";
const FEE: u64 = 1_000_000;
/// A Ledger signs an off-chain message of at most 1,212 bytes.
pub(super) const LEDGER_TEXT_BUDGET: usize = 1_212;

#[test]
#[allow(clippy::print_stdout, reason = "the test prints each signed text")]
fn sol_send_text_fits_with_or_without_a_lane_or_relay_fee() {
    for (use_lane, pay_relay) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
        let source = setup.wallet.system_address();
        setup.svm.airdrop(&source, 2 * SOL).unwrap();
        let lane = use_lane.then(|| {
            let address = initialize_lane(&mut setup, &Keypair::new_from_array([0x8a; 32])).unwrap();
            let created = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
            setup.svm.warp_to_slot(created.saturating_add(1));
            address
        });

        let payer = setup.payer.pubkey();
        let fee = pay_relay.then(|| NonZeroU64::new(FEE).unwrap());
        let send_plan = setup.paid_plan(SYSTEM_TRANSFER, source, Address::default(), SOL, fee).unwrap();
        let vector = setup.prepare(&send_plan, lane.as_ref()).unwrap();

        println!("lane={use_lane}, relay fee={pay_relay}\nVector ({} bytes)\n{}\n", vector.text.len(), vector.text);
        assert!(vector.text.len() <= LEDGER_TEXT_BUDGET);
        assert!(!vector.text.contains("\nRent:"));

        let signature = setup.owner.sign_message(vector.text.as_bytes());
        let instructions = vector.instructions(signature.as_ref(), None).unwrap();
        assert!(instructions.iter().all(|ix| ix.program_id != registry::ID));
        let payer_before = lamports(&setup.svm, &payer);
        let sent = send(&mut setup.svm, &instructions, &[&setup.payer]).unwrap();
        let path = match (use_lane, pay_relay) {
            (false, false) => "Vector SOL transfer without a relay fee",
            (false, true) => "Vector SOL transfer with a relay fee",
            (true, false) => "Vector SOL transfer with a lane",
            (true, true) => "Vector SOL transfer with a lane and relay fee",
        };
        report(path, &setup.payer, &instructions, &sent).unwrap();

        assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
        let amount = if pay_relay { FEE } else { 0 };
        assert_eq!(lamports(&setup.svm, &source), SOL - amount);
        assert_eq!(lamports(&setup.svm, &payer) + sent.fee, payer_before + amount);
    }
}

/// The relay fee is a field of `execute`, and the text states it. A text without the fee does not
/// authorize a paid `execute`, and a paid text does not authorize an `execute` of another fee or
/// recipient.
#[test]
fn rejects_an_unsigned_or_changed_relay_payment() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 2 * SOL).unwrap();
    let plain_plan = setup.plan(SYSTEM_TRANSFER, source, Address::default(), SOL).unwrap();
    let paid_plan = setup.paid_plan(SYSTEM_TRANSFER, source, Address::default(), SOL, NonZeroU64::new(FEE)).unwrap();
    let larger_plan =
        setup.paid_plan(SYSTEM_TRANSFER, source, Address::default(), SOL, NonZeroU64::new(2 * FEE)).unwrap();
    let plain = setup.prepare(&plain_plan, None).unwrap();
    let paid = setup.prepare(&paid_plan, None).unwrap();
    let unpaid_signature = setup.owner.sign_message(plain.text.as_bytes());
    let signature = setup.owner.sign_message(paid.text.as_bytes());
    let without_line = paid.instructions(unpaid_signature.as_ref(), None).unwrap();
    let without_fee = plain.instructions(signature.as_ref(), None).unwrap();
    let instructions = setup.prepare(&paid_plan, None).unwrap().instructions(signature.as_ref(), None).unwrap();
    let larger = setup.prepare(&larger_plan, None).unwrap().instructions(signature.as_ref(), None).unwrap();

    let mut changed_amount = instructions.clone();
    *passthrough(&mut changed_amount).unwrap() = passthrough_of(&larger).unwrap().clone();
    let mut changed_recipient = instructions.clone();
    let fee_payer = &mut passthrough(&mut changed_recipient).unwrap().accounts[EXECUTE_FEE_PAYER];
    fee_payer.pubkey = setup.recipient;
    fee_payer.is_signer = false;

    let wrong_signature = verify_error(VectorTextError::WrongSignature);
    let cases = [
        (without_line, &wrong_signature),
        (without_fee, &wrong_signature),
        (changed_amount, &wrong_signature),
        (changed_recipient, &wrong_signature),
    ];
    for (transaction, expected) in cases {
        let error = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
        assert_eq!(&error.error, expected, "{error}");
    }

    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
    assert_eq!(lamports(&setup.svm, &setup.recipient), SOL);
}

/// The `Passthrough` of a text runs one call, `execute`. A relay payment after it is refused by the
/// registry, and a payment before it makes the calls a direct op, which the text does not sign.
#[test]
fn rejects_a_second_or_misplaced_relay_payment() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    let payer = setup.payer.pubkey();
    setup.svm.airdrop(&source, 2 * SOL).unwrap();
    let plan = setup.paid_plan(SYSTEM_TRANSFER, source, Address::default(), SOL, NonZeroU64::new(FEE)).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();
    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let signed = statement.inline.signed_transaction(signature.as_ref()).unwrap();
    let payment = intents_planner::Instruction {
        program: intents_spec::Address::default(),
        accounts: vec![
            intents_planner::AccountMeta {
                address: spec_address(&source),
                role: intents_spec::AccountRole::WritableSigner,
            },
            intents_planner::AccountMeta { address: spec_address(&payer), role: intents_spec::AccountRole::Writable },
        ],
        data: [&[2, 0, 0, 0][..], &FEE.to_le_bytes()].concat(),
    };

    for payment_first in [false, true] {
        let mut transaction = signed.clone();
        let passthrough = transaction.instructions.last_mut().unwrap();
        add_call(passthrough, &payment, payment_first);
        let instructions = bound(
            intents_planner::Transaction { budget: BUDGET, ..transaction },
            &setup.verifier,
            &statement.inline.nonce,
        )
        .unwrap();
        let error = send(&mut setup.svm, &instructions, &[&setup.payer]).unwrap_err();
        let expected = match payment_first {
            true => verify_error(ProgramError::InvalidInstructionData),
            false => verify_error(registry::RegistryError::WrongInstruction),
        };
        assert_eq!(error.error, expected, "{error}");
    }

    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

/// The position of the fee payer of `execute` among the `Passthrough` accounts: the instructions
/// sysvar, the Vector account, the registry program, then the accounts of `execute`.
const EXECUTE_FEE_PAYER: usize = 3;

/// Adds `call` to the calls of `passthrough`, first or last. A call is its account count, its data
/// length and its data, and its program and accounts follow the accounts of the calls before it.
fn add_call(passthrough: &mut intents_planner::Instruction, call: &intents_planner::Instruction, first: bool) {
    const CALLS: usize = 4;

    passthrough.data[3] += 1;
    let len = u16::try_from(call.data.len()).unwrap();
    let encoded = [&[u8::try_from(call.accounts.len()).unwrap()][..], &len.to_le_bytes(), &call.data].concat();
    let metas = core::iter::once(intents_planner::AccountMeta {
        address: call.program,
        role: intents_spec::AccountRole::Readonly,
    })
    .chain(call.accounts.iter().map(|meta| intents_planner::AccountMeta {
        role: intents_spec::AccountRole::new(meta.role.writable(), false),
        ..*meta
    }));

    match first {
        true => {
            passthrough.data.splice(CALLS..CALLS, encoded);
            passthrough.accounts.splice(2..2, metas);
        }
        false => {
            passthrough.data.extend(encoded);
            passthrough.accounts.extend(metas);
        }
    }
}

fn passthrough(instructions: &mut [Instruction]) -> Option<&mut Instruction> {
    instructions.iter_mut().find(|ix| ix.program_id == VECTOR_ID && ix.data.starts_with(&[PASSTHROUGH]))
}

/// The most plain SOL sends that one flow text holds and that lands, for each owner scheme, with
/// and without a relay fee. Each send has its own recipient address. A labeled wallet prints as
/// `"Bunker 0"`, as the service plans a wallet that its own book labels.
#[test]
#[ignore]
#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn measure_the_most_sol_sends_in_one_flow() {
    for (scheme, ml_dsa) in [("Ed25519", false), ("ML-DSA-44", true)] {
        for fee in [None, NonZeroU64::new(FEE)] {
            for label in [None, Some("Bunker 0")] {
                let lands = |sends: usize| sends_land(Flow { sends, ml_dsa, fee, label });
                let most = (1..=16).take_while(|sends| lands(*sends).is_ok()).last().unwrap_or(0);
                let landed = lands(most).unwrap();
                let refused = lands(most + 1).unwrap_err();

                println!(
                    "MEASURE {scheme} flow of SOL sends, relay fee {}, wallet label {label:?}: {most} sends land, {} text bytes, {} CU; {} sends fail: {refused}",
                    fee.is_some(),
                    landed.text_bytes,
                    landed.compute_units,
                    most + 1
                );
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Flow {
    sends: usize,
    ml_dsa: bool,
    fee: Option<NonZeroU64>,
    label: Option<&'static str>,
}

#[derive(Debug)]
struct LandedFlow {
    text_bytes: usize,
    compute_units: u64,
}

/// Lands a flow of `flow.sends` transfers of 0.001 SOL, each to its own recipient.
fn sends_land(flow: Flow) -> Result<LandedFlow, Failure> {
    const SEED: u8 = 7;
    const SENT: u64 = 1_000_000;

    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER)?;
    if flow.ml_dsa {
        super::mldsa44::install(&mut setup, SEED)?;
    }

    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 2 * SOL).map_err(|error| failure(format!("{error:?}")))?;
    let book = flow.label.map(|label| label_wallet(&mut setup, label)).transpose()?;
    let documents = (0..flow.sends)
        .map(|index| {
            setup.recipient = Address::new_from_array([u8::try_from(index).unwrap() | 0x80; 32]);
            let intent = setup.intent("system.token.transfer", source, Address::default(), SENT);

            setup.published.compile(&intent, &setup.payer.pubkey())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let first = documents.first().unwrap().request();
    let request = PlanRequest {
        intents: documents.iter().map(|documents| documents.as_intent()).collect(),
        principal: Some(spec_address(&source)),
        reviewer: Some(spec_address(&source)),
        labels: book,
        issued_at: NOW,
        relay_fee: flow.fee,
        ..first
    };
    let plan = prepare_request(&setup.svm, &request, Vec::new()).map_err(|error| failure(format!("{error:?}")))?;
    let statement = setup.prepare(&plan, None)?;
    let text_bytes = statement.text.len();
    let text = statement.text.clone();
    let instructions = match flow.ml_dsa {
        true => super::mldsa44::instructions(&mut setup, statement, SEED, &text)?,
        false => statement.instructions(setup.owner.sign_message(text.as_bytes()).as_ref(), None)?,
    };
    let sent = send(&mut setup.svm, &instructions, &[&setup.payer])?;

    Ok(LandedFlow { text_bytes, compute_units: sent.compute_units_consumed })
}

/// Writes the wallet's own label book with one entry: `label` for the system wallet.
fn label_wallet(setup: &mut Setup, label: &str) -> Result<intents_spec::Address, Failure> {
    use intents_spec::registry::labels::{KindV1, LabelV1, LabelsHeaderV1, LABELS_DISCRIMINATOR, OWN_BOOK_NAME_HASH};

    let system = spec_address(&setup.wallet.system_address());
    let kind = KindV1::new("wallet").map_err(|error| failure(format!("{error:?}")))?;
    let entry = LabelV1::new(&system, system, intents_spec::wire::Index::new(0), label)
        .map_err(|error| failure(format!("{error:?}")))?;
    let header = LabelsHeaderV1 {
        authority: system,
        owner: system,
        name_hash: OWN_BOOK_NAME_HASH,
        kind_count: 1,
        ..LabelsHeaderV1::default()
    };
    let tail = [bytemuck::bytes_of(&kind), bytemuck::bytes_of(&entry)].concat();
    let length = u32::try_from(tail.len()).unwrap().to_le_bytes();
    let data = [&LABELS_DISCRIMINATOR[..], bytemuck::bytes_of(&header), &length, &tail].concat();
    let book = intents_registry_client::labels_address(&system, "").map_err(|error| failure(error.to_string()))?;
    let lamports = setup.svm.minimum_balance_for_rent_exemption(data.len());
    let account = solana_account::Account { lamports, data, owner: registry::ID, executable: false, rent_epoch: 0 };
    setup.svm.set_account(Address::new_from_array(book.0), account).map_err(|error| failure(format!("{error:?}")))?;

    Ok(book)
}
