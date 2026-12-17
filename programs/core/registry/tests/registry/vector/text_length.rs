use core::num::NonZeroU64;

use super::*;

const SYSTEM_TRANSFER: &str = "system.token.transfer";
const FEE: u64 = 1_000_000;
/// A Ledger signs an off-chain message of at most 1,212 bytes.
const LEDGER_TEXT_BUDGET: usize = 1_212;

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
        let send_plan = setup.plan(SYSTEM_TRANSFER, source, Address::default(), SOL).unwrap();
        let vector = setup.prepare_with_relay(&send_plan, lane.as_ref(), fee).unwrap();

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
        let scratch = registry::state::scratch::scratch_address(&payer).unwrap().0;
        assert_eq!(lamports(&setup.svm, &scratch), 0);
        let amount = if pay_relay { FEE } else { 0 };
        assert_eq!(lamports(&setup.svm, &source), SOL - amount);
        assert_eq!(lamports(&setup.svm, &payer) + sent.fee, payer_before + amount);
    }
}

#[test]
fn rejects_an_unsigned_or_changed_relay_payment() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 2 * SOL).unwrap();
    let plan = setup.plan(SYSTEM_TRANSFER, source, Address::default(), SOL).unwrap();
    let fee = NonZeroU64::new(FEE);
    let plain = setup.prepare(&plan, None).unwrap();
    let paid = setup.prepare_with_relay(&plan, None, fee).unwrap();
    let unpaid_signature = setup.owner.sign_message(plain.text.as_bytes());
    let signature = setup.owner.sign_message(paid.text.as_bytes());
    let without_line = paid.instructions(unpaid_signature.as_ref(), None).unwrap();
    let without_transfer = plain.instructions(signature.as_ref(), None).unwrap();
    let instructions =
        setup.prepare_with_relay(&plan, None, fee).unwrap().instructions(signature.as_ref(), None).unwrap();

    let mut changed_amount = instructions.clone();
    *passthrough(&mut changed_amount).unwrap().data.last_chunk_mut::<8>().unwrap() = (2 * FEE).to_le_bytes();
    let mut changed_recipient = instructions.clone();
    passthrough(&mut changed_recipient).unwrap().accounts.last_mut().unwrap().pubkey = setup.recipient;
    let mut changed_source = instructions.clone();
    passthrough(&mut changed_source).unwrap().accounts.iter_mut().rev().nth(1).unwrap().pubkey = setup.recipient;

    let wrong_signature = verify_error(VectorTextError::WrongSignature);
    let bad_data = verify_error(ProgramError::InvalidInstructionData);
    let cases = [
        (without_line, &wrong_signature),
        (without_transfer, &wrong_signature),
        (changed_amount, &wrong_signature),
        (changed_recipient, &bad_data),
        (changed_source, &bad_data),
    ];
    for (transaction, expected) in cases {
        let error = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
        assert_eq!(&error.error, expected, "{error}");
    }

    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
    assert_eq!(lamports(&setup.svm, &setup.recipient), SOL);
}

#[test]
fn rejects_a_second_or_misplaced_relay_payment() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    let payer = setup.payer.pubkey();
    setup.svm.airdrop(&source, 2 * SOL).unwrap();
    let plan = setup.plan(SYSTEM_TRANSFER, source, Address::default(), SOL).unwrap();
    let fee = NonZeroU64::new(FEE).unwrap();
    let paid = setup.prepare_with_relay(&plan, None, Some(fee)).unwrap();
    let signature = setup.owner.sign_message(paid.text.as_bytes());
    let checked = setup.checked_span(&plan, true).unwrap();
    let payment = checked.relay_payment(source, payer, fee).unwrap();
    let [primary, end] = checked.passthrough().try_into().unwrap();
    let bad_data = ProgramError::InvalidInstructionData;
    let cases = [
        (vec![primary.clone(), end.clone(), payment.clone(), payment.clone()], bad_data.clone()),
        (vec![payment.clone(), primary.clone(), end.clone()], ProgramError::NotEnoughAccountKeys),
        (vec![primary.clone(), payment.clone(), end], bad_data.clone()),
        (vec![primary, payment], bad_data),
    ];

    for (calls, expected) in cases {
        let checked = setup.checked_span(&plan, true).unwrap();
        let transaction = setup
            .prepare_checked(checked, &calls, None, Some(fee))
            .unwrap()
            .instructions(signature.as_ref(), None)
            .unwrap();
        let error = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
        assert_eq!(error.error, verify_error(expected), "{error}");
    }

    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

fn passthrough(instructions: &mut [Instruction]) -> Option<&mut Instruction> {
    instructions.iter_mut().find(|ix| ix.program_id == VECTOR_ID && ix.data.starts_with(&[PASSTHROUGH]))
}
