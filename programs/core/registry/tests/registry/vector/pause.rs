//! The program upgrade authority creates the pause and names its admin. The pause authority starts
//! a pause. The admin starts and ends a pause, and names the pause authority. A pause has no expiry.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    reason = "the helpers panic like the tests that call them"
)]

use intents_check_call::vector::verifier_paused;
use intents_vector_text::VectorTextError;

use super::*;

const UNAUTHORIZED: &str = "MissingRequiredSignature";
/// The System program refuses to allocate the pause again: `SystemError::AccountAlreadyInUse`.
const ALREADY_CREATED: &str = "Custom(0)";

struct Paused {
    setup: Setup,
    transaction: Vec<Instruction>,
}

fn funded(setup: &mut Setup) -> Keypair {
    let key = Keypair::new();
    setup.svm.airdrop(&key.pubkey(), SOL).unwrap();

    key
}

fn pause_data(pause: Address, data: Vec<u8>, signer: &Keypair) -> Instruction {
    let accounts = vec![AccountMeta::new(pause, false), AccountMeta::new_readonly(signer.pubkey(), true)];

    Instruction { program_id: VERIFIER, accounts, data }
}

pub(super) fn set_paused(pause: Address, paused: bool, signer: &Keypair) -> Instruction {
    pause_data(pause, vec![if paused { 0x81 } else { 0x82 }], signer)
}

fn set_authority(pause: Address, next: &Address, signer: &Keypair) -> Instruction {
    pause_data(pause, [&[0x83][..], next.as_ref()].concat(), signer)
}

fn set_admin(pause: Address, next: &Address, signer: &Keypair) -> Instruction {
    let mut instruction = pause_data(pause, [&[0x84][..], next.as_ref()].concat(), signer);
    instruction.accounts.push(AccountMeta::new_readonly(program_data(), false));

    instruction
}

fn program_data() -> Address {
    Address::find_program_address(&[VERIFIER.as_ref()], &Address::new_from_array(LOADER.0)).0
}

fn initialize(pause: Address, signer: &Keypair) -> Instruction {
    let data = [&[0x80][..], signer.pubkey().as_ref(), signer.pubkey().as_ref()].concat();
    let accounts = vec![
        AccountMeta::new(signer.pubkey(), true),
        AccountMeta::new_readonly(signer.pubkey(), true),
        AccountMeta::new_readonly(program_data(), false),
        AccountMeta::new(pause, false),
        AccountMeta::new_readonly(Address::default(), false),
    ];

    Instruction { program_id: VERIFIER, accounts, data }
}

fn refused_with(failed: &Failure, reason: &str) -> bool {
    failed.error == format!("InstructionError(0, {reason})")
}

fn paused_setup() -> Result<Paused, Failure> {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER)?;
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).map_err(|error| failure(format!("{error:?}")))?;
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL)?;
    let transaction = setup.signed(&plan, None)?;

    Ok(Paused { setup, transaction })
}

/// The verifier refuses the text, and the service reads the pause as the verifier does.
fn is_paused(setup: &mut Setup, transaction: &[Instruction]) -> bool {
    let failed = send(&mut setup.svm, transaction, &[&setup.payer]).unwrap_err();
    let pause = setup.svm.get_account(&setup.pause).unwrap();

    failed.error == verify_error(VectorTextError::Paused) && verifier_paused(&pause.data) == Some(true)
}

#[test]
fn the_pause_address_is_the_pda_of_its_seed() {
    let setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();

    assert_eq!(Address::find_program_address(&[b"pause"], &VERIFIER).0, setup.pause);
}

#[test]
fn only_the_upgrade_authority_creates_the_pause_once() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let impostor = funded(&mut setup);

    let refused = send(&mut setup.svm, &[initialize(setup.pause, &impostor)], &[&impostor]).unwrap_err();
    assert!(refused_with(&refused, UNAUTHORIZED), "{refused}");

    let again = send(&mut setup.svm, &[initialize(setup.pause, &setup.payer)], &[&setup.payer]).unwrap_err();
    assert!(refused_with(&again, ALREADY_CREATED), "{again}");
}

#[test]
fn a_pause_holds_until_the_admin_ends_it() {
    let Paused { mut setup, transaction } = paused_setup().unwrap();
    let stranger = funded(&mut setup);
    let source = setup.wallet.system_address();

    let refused = send(&mut setup.svm, &[set_paused(setup.pause, true, &stranger)], &[&stranger]).unwrap_err();
    assert!(refused_with(&refused, UNAUTHORIZED), "{refused}");

    send(&mut setup.svm, &[set_paused(setup.pause, true, &setup.payer)], &[&setup.payer]).unwrap();
    let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp = clock.unix_timestamp.saturating_add(30);
    setup.svm.set_sysvar(&clock);
    assert!(is_paused(&mut setup, &transaction));

    let refused = send(&mut setup.svm, &[set_paused(setup.pause, false, &stranger)], &[&stranger]).unwrap_err();
    assert!(refused_with(&refused, UNAUTHORIZED), "{refused}");
    assert!(is_paused(&mut setup, &transaction));
    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);

    send(&mut setup.svm, &[set_paused(setup.pause, false, &setup.payer)], &[&setup.payer]).unwrap();
    assert_eq!(verifier_paused(&setup.svm.get_account(&setup.pause).unwrap().data), Some(false));
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

#[test]
fn only_the_admin_replaces_the_pause_authority_and_only_the_upgrade_authority_replaces_the_admin() {
    let Paused { mut setup, transaction } = paused_setup().unwrap();
    let [admin, next, stranger] = [(); 3].map(|()| funded(&mut setup));

    let refused =
        send(&mut setup.svm, &[set_admin(setup.pause, &admin.pubkey(), &stranger)], &[&stranger]).unwrap_err();
    assert!(refused_with(&refused, UNAUTHORIZED), "{refused}");
    send(&mut setup.svm, &[set_admin(setup.pause, &admin.pubkey(), &setup.payer)], &[&setup.payer]).unwrap();

    let old_admin = send(&mut setup.svm, &[set_authority(setup.pause, &next.pubkey(), &setup.payer)], &[&setup.payer]);
    assert!(refused_with(&old_admin.unwrap_err(), UNAUTHORIZED));
    send(&mut setup.svm, &[set_authority(setup.pause, &next.pubkey(), &admin)], &[&admin]).unwrap();

    let old_authority = send(&mut setup.svm, &[set_paused(setup.pause, true, &setup.payer)], &[&setup.payer]);
    assert!(refused_with(&old_authority.unwrap_err(), UNAUTHORIZED));
    send(&mut setup.svm, &[set_paused(setup.pause, true, &next)], &[&next]).unwrap();
    assert!(is_paused(&mut setup, &transaction));
}

#[test]
fn the_pause_authority_only_pauses_and_the_admin_pauses_and_unpauses() {
    let Paused { mut setup, transaction } = paused_setup().unwrap();
    let [admin, authority] = [(); 2].map(|()| funded(&mut setup));
    let paused = |setup: &Setup| verifier_paused(&setup.svm.get_account(&setup.pause).unwrap().data);
    send(&mut setup.svm, &[set_admin(setup.pause, &admin.pubkey(), &setup.payer)], &[&setup.payer]).unwrap();
    send(&mut setup.svm, &[set_authority(setup.pause, &authority.pubkey(), &admin)], &[&admin]).unwrap();

    send(&mut setup.svm, &[set_paused(setup.pause, true, &authority)], &[&authority]).unwrap();
    let refused = send(&mut setup.svm, &[set_paused(setup.pause, false, &authority)], &[&authority]).unwrap_err();
    assert!(refused_with(&refused, UNAUTHORIZED), "{refused}");
    assert!(is_paused(&mut setup, &transaction));

    send(&mut setup.svm, &[set_paused(setup.pause, false, &admin)], &[&admin]).unwrap();
    assert_eq!(paused(&setup), Some(false));

    send(&mut setup.svm, &[set_paused(setup.pause, true, &admin)], &[&admin]).unwrap();
    assert_eq!(paused(&setup), Some(true));
}
