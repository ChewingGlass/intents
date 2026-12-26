//! The program upgrade authority creates the pause and names its admin. The pause authority starts
//! a pause. The admin starts and ends a pause, and names the pause authority. A pause ends by itself
//! after `MAX_PAUSE_SECONDS`, and the next one starts only `MIN_RUNNING_SECONDS` after it ends.
//! A test that waits out a bound starts its pauses that long before `NOW`, so the text that it signed
//! for `NOW` is in its window when it lands.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    reason = "the helpers panic like the tests that call them"
)]

use intents_check_call::vector::verifier_paused;
use intents_vector_text::VectorTextError;
use text_ed25519::state::{MAX_PAUSE_SECONDS, MIN_RUNNING_SECONDS};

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

/// The pause as the service reads it at the Clock's unix time.
fn paused(setup: &Setup) -> Option<bool> {
    let now = setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp;

    verifier_paused(&setup.svm.get_account(&setup.pause).unwrap().data, u64::try_from(now).unwrap())
}

fn set_time(setup: &mut Setup, unix_time: u64) {
    let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp = i64::try_from(unix_time).unwrap();
    setup.svm.set_sysvar(&clock);
}

fn advance_time(setup: &mut Setup, seconds: u64) {
    let now = setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp;
    set_time(setup, u64::try_from(now).unwrap() + seconds);
}

/// The verifier refuses the text, and the service reads the pause as the verifier does.
fn is_paused(setup: &mut Setup, transaction: &[Instruction]) -> bool {
    let failed = send(&mut setup.svm, transaction, &[&setup.payer]).unwrap_err();

    failed.error == verify_error(VectorTextError::Paused) && paused(setup) == Some(true)
}

#[test]
fn the_pause_address_is_the_pda_of_its_seed() {
    let setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();

    assert_eq!(Address::find_program_address(&[b"pause"], &VERIFIER).0, setup.pause);
}

/// A copy of the pause at another address is not the pause, even when the verifier owns it.
#[test]
fn a_verify_refuses_a_copy_of_the_pause() {
    let Paused { mut setup, mut transaction } = paused_setup().unwrap();
    let copy = Address::new_unique();
    let pause = setup.svm.get_account(&setup.pause).unwrap();
    setup.svm.set_account(copy, pause).unwrap();

    let verify = &mut transaction[verify_position()];
    let meta = verify.accounts.iter_mut().find(|meta| meta.pubkey == setup.pause).unwrap();
    meta.pubkey = copy;

    let refused = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert_eq!(refused.error, verify_error(anchor_lang::prelude::ErrorCode::ConstraintSeeds));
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
fn no_pause_role_goes_to_the_zero_address() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let zero = Address::default();

    let authority = send(&mut setup.svm, &[set_authority(setup.pause, &zero, &setup.payer)], &[&setup.payer]);
    assert!(refused_with(&authority.unwrap_err(), "InvalidArgument"));
    let admin = send(&mut setup.svm, &[set_admin(setup.pause, &zero, &setup.payer)], &[&setup.payer]);
    assert!(refused_with(&admin.unwrap_err(), "InvalidArgument"));

    setup.svm.set_account(setup.pause, solana_account::Account::default()).unwrap();
    for [authority, admin] in [[zero, setup.payer.pubkey()], [setup.payer.pubkey(), zero]] {
        let mut create = initialize(setup.pause, &setup.payer);
        create.data = [&[0x80][..], authority.as_ref(), admin.as_ref()].concat();
        let refused = send(&mut setup.svm, &[create], &[&setup.payer]).unwrap_err();
        assert!(refused_with(&refused, "InvalidArgument"), "{refused}");
    }

    send(&mut setup.svm, &[initialize(setup.pause, &setup.payer)], &[&setup.payer]).unwrap();
}

#[test]
fn a_pause_holds_until_the_admin_ends_it() {
    let Paused { mut setup, transaction } = paused_setup().unwrap();
    let stranger = funded(&mut setup);
    let source = setup.wallet.system_address();

    let refused = send(&mut setup.svm, &[set_paused(setup.pause, true, &stranger)], &[&stranger]).unwrap_err();
    assert!(refused_with(&refused, UNAUTHORIZED), "{refused}");

    send(&mut setup.svm, &[set_paused(setup.pause, true, &setup.payer)], &[&setup.payer]).unwrap();
    advance_time(&mut setup, 30);
    assert!(is_paused(&mut setup, &transaction));

    let refused = send(&mut setup.svm, &[set_paused(setup.pause, false, &stranger)], &[&stranger]).unwrap_err();
    assert!(refused_with(&refused, UNAUTHORIZED), "{refused}");
    assert!(is_paused(&mut setup, &transaction));
    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);

    send(&mut setup.svm, &[set_paused(setup.pause, false, &setup.payer)], &[&setup.payer]).unwrap();
    assert_eq!(paused(&setup), Some(false));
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
    send(&mut setup.svm, &[set_admin(setup.pause, &admin.pubkey(), &setup.payer)], &[&setup.payer]).unwrap();
    send(&mut setup.svm, &[set_authority(setup.pause, &authority.pubkey(), &admin)], &[&admin]).unwrap();

    send(&mut setup.svm, &[set_paused(setup.pause, true, &authority)], &[&authority]).unwrap();
    let refused = send(&mut setup.svm, &[set_paused(setup.pause, false, &authority)], &[&authority]).unwrap_err();
    assert!(refused_with(&refused, UNAUTHORIZED), "{refused}");
    assert!(is_paused(&mut setup, &transaction));

    send(&mut setup.svm, &[set_paused(setup.pause, false, &admin)], &[&admin]).unwrap();
    assert_eq!(paused(&setup), Some(false));

    advance_time(&mut setup, MIN_RUNNING_SECONDS - 1);
    let early = send(&mut setup.svm, &[set_paused(setup.pause, true, &admin)], &[&admin]).unwrap_err();
    assert!(refused_with(&early, "Custom(13)"), "{early}");

    advance_time(&mut setup, 1);
    send(&mut setup.svm, &[set_paused(setup.pause, true, &admin)], &[&admin]).unwrap();
    assert_eq!(paused(&setup), Some(true));
}

/// A pause ends by itself, so a stolen or lost admin key cannot hold the wallets of the verifier
/// for ever. The verifier runs again once the pause's end passes, with no unpause.
#[test]
fn a_pause_ends_by_itself() {
    let Paused { mut setup, transaction } = paused_setup().unwrap();
    let source = setup.wallet.system_address();
    set_time(&mut setup, NOW - MAX_PAUSE_SECONDS);
    send(&mut setup.svm, &[set_paused(setup.pause, true, &setup.payer)], &[&setup.payer]).unwrap();

    set_time(&mut setup, NOW - 1);
    assert!(is_paused(&mut setup, &transaction));

    set_time(&mut setup, NOW);
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

/// A stolen admin key cannot chain pauses: a new pause starts only after the verifier ran for
/// `MIN_RUNNING_SECONDS`, so the owners have that long to migrate.
#[test]
fn a_new_pause_waits_for_the_verifier_to_run() {
    let Paused { mut setup, transaction } = paused_setup().unwrap();
    set_time(&mut setup, NOW - MAX_PAUSE_SECONDS - MIN_RUNNING_SECONDS);
    let pause =
        |setup: &mut Setup| send(&mut setup.svm, &[set_paused(setup.pause, true, &setup.payer)], &[&setup.payer]);
    pause(&mut setup).unwrap();

    let extended = pause(&mut setup).unwrap_err();
    assert!(refused_with(&extended, "Custom(13)"), "{extended}");

    advance_time(&mut setup, MAX_PAUSE_SECONDS);
    let chained = pause(&mut setup).unwrap_err();
    assert!(refused_with(&chained, "Custom(13)"), "{chained}");
    assert_eq!(paused(&setup), Some(false));

    advance_time(&mut setup, MIN_RUNNING_SECONDS);
    pause(&mut setup).unwrap();
    assert!(is_paused(&mut setup, &transaction));
}
