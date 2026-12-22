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
    let text_differs = verify_error(registry::RegistryError::TextDiffers);
    let cases = [
        (without_line, &wrong_signature),
        (without_fee, &wrong_signature),
        (changed_amount, &text_differs),
        (changed_recipient, &text_differs),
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
