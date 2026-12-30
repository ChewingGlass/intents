//! `solana.org/pmp.program.setIdl` for a canonical metadata account, whose authority is the
//! program's upgrade authority.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::PlanError;
use intents_program_testing::{fixture_program, prepare, send, Documents};
use solana_address::Address;

const PROGRAM_BUILDER: &[u8] = include_bytes!("../../../target/deploy/program_builder.so");
const EXECUTABLE: &[u8] = include_bytes!("../../../target/deploy/test_builder.so");
const LOADER: Address = Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");
const PROGRAM_METADATA: Address = Address::from_str_const("ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S");
const PROGRAM_TESTING: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../crates/testing/program-testing");
const INTERFACE: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/program/setIdl.json");
const IMPLEMENTATION: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/pmp/program/setIdl.json");
const RELEASE_INTERFACE: &str =
    include_str!("../../../../definitions/solana.org/compiled/interfaces/program/release.json");
const RELEASE: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/bpf/program/release.json");
const SOL: u64 = 1_000_000_000;
const HEADER_LEN: usize = 96;
const DATA_LENGTH: core::ops::Range<usize> = 87..91;

struct Setup {
    svm: LiteSVM,
    documents: Documents,
    signer: Keypair,
    authority: Address,
    program: Address,
    buffer: Address,
}

/// A canonical metadata account with no authority of its own, a buffer that the signer holds, and
/// program data that names the signer and that `program_data_owner` owns.
fn setup(program_data_owner: Address) -> Result<Setup, String> {
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(program_builder::ID, PROGRAM_BUILDER).map_err(debug)?;
    let program_metadata = fixture_program(PROGRAM_TESTING, "program_metadata.so")?;
    svm.add_program(PROGRAM_METADATA, &program_metadata).map_err(debug)?;
    let signer = Keypair::new();
    let authority = signer.pubkey();
    svm.airdrop(&authority, SOL).map_err(debug)?;

    let program = Address::new_unique();
    svm.add_program(program, EXECUTABLE).map_err(debug)?;
    let (program_data, _) = Address::find_program_address(&[program.as_ref()], &LOADER);
    let loader_state = [&3u32.to_le_bytes()[..], &0u64.to_le_bytes(), &[1], authority.as_ref()].concat();
    set_account(&mut svm, program_data, program_data_owner, [loader_state, EXECUTABLE.to_vec()].concat())?;

    let seed = *b"idl\0\0\0\0\0\0\0\0\0\0\0\0\0";
    let (metadata, _) = Address::find_program_address(&[program.as_ref(), &seed], &PROGRAM_METADATA);
    let canonical = [&[2][..], program.as_ref(), &[0; 32], &[1, 1], &seed, &[1, 2, 1]].concat();
    set_account(&mut svm, metadata, PROGRAM_METADATA, [padded_header(canonical), b"old".to_vec()].concat())?;

    let buffer = Address::new_unique();
    let held = [&[1][..], &[0; 32], authority.as_ref()].concat();
    set_account(&mut svm, buffer, PROGRAM_METADATA, [padded_header(held), b"new".to_vec()].concat())?;

    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/program.setIdl@^1",
  "implementation": "solana.org/pmp.program.setIdl@^1",
  "inputs": {{ "authority": "{authority}", "program": "{program}", "buffer": "{buffer}" }}
}}"#
    );
    let documents = Documents::compile(&[INTERFACE], &[IMPLEMENTATION], &intent, &authority)?.built_only();

    Ok(Setup { svm, documents, signer, authority, program, buffer })
}

fn padded_header(mut fields: Vec<u8>) -> Vec<u8> {
    fields.resize(HEADER_LEN, 0);

    fields
}

fn set_account(svm: &mut LiteSVM, address: Address, owner: Address, data: Vec<u8>) -> Result<(), String> {
    let lamports = svm.minimum_balance_for_rent_exemption(data.len());
    let account = solana_account::Account { lamports, data, owner, executable: false, rent_epoch: 0 };

    svm.set_account(address, account).map_err(debug)
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}

#[test]
fn the_upgrade_authority_sets_a_canonical_idl() {
    let setup = setup(LOADER).unwrap();

    let plan = prepare(&setup.svm, &setup.documents).unwrap();

    assert!(plan.message.contains("json/utf8/zlib"), "{}", plan.message);
}

#[test]
fn program_data_that_the_loader_does_not_own_is_refused() {
    let setup = setup(Address::new_unique()).unwrap();

    let refused = prepare(&setup.svm, &setup.documents);

    assert!(
        matches!(&refused, Err(PlanError::Simulation { error, .. }) if error.contains("InvalidAccountData")),
        "{refused:?}"
    );
}

/// The accounts struct types the buffer, so an account of another kind fails before the build.
#[test]
fn a_metadata_account_as_the_buffer_fails() {
    let mut setup = setup(LOADER).unwrap();
    let mut buffer = setup.svm.get_account(&setup.buffer).unwrap();
    buffer.data[0] = 2;
    setup.svm.set_account(setup.buffer, buffer).unwrap();

    let failed = prepare(&setup.svm, &setup.documents);

    assert!(matches!(&failed, Err(PlanError::Simulation { .. })), "{failed:?}");
}

/// A release takes the accounts of the upgrade first, then those of the IDL set.
#[test]
fn a_release_builds_the_upgrade_and_the_idl_set() {
    let mut setup = setup(LOADER).unwrap();
    let Setup { authority, program, buffer: idl_buffer, .. } = setup;
    let buffer = Address::new_unique();
    let held = [&1u32.to_le_bytes()[..], &[1], authority.as_ref(), EXECUTABLE].concat();
    set_account(&mut setup.svm, buffer, LOADER, held).unwrap();
    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/program.release@^2",
  "implementation": "solana.org/bpf.program.release@^2",
  "inputs": {{
    "authority": "{authority}",
    "program": "{program}",
    "buffer": "{buffer}",
    "idlBuffer": "{idl_buffer}"
  }}
}}"#
    );
    let documents = Documents::compile(&[RELEASE_INTERFACE], &[RELEASE], &intent, &authority).unwrap().built_only();

    let plan = prepare(&setup.svm, &documents).unwrap();

    assert!(plan.message.contains("json/utf8/zlib"), "{}", plan.message);
}

/// The program metadata program reads the buffer and does not write it, so the builder passes it
/// read-only. The vendored IDL marks it writable.
#[test]
fn the_set_copies_the_buffer_into_the_metadata_and_leaves_the_buffer() {
    let mut setup = setup(LOADER).unwrap();
    let metadata = canonical_metadata(&setup);
    let buffer_before = setup.svm.get_account(&setup.buffer).unwrap();

    let plan = prepare(&setup.svm, &setup.documents).unwrap();
    send(&mut setup.svm, &plan, &[&setup.signer]).unwrap();

    let stored = setup.svm.get_account(&metadata).unwrap().data;
    assert_eq!(stored.get(HEADER_LEN..), Some(&b"new"[..]));
    assert_eq!(stored.get(DATA_LENGTH), Some(&3u32.to_le_bytes()[..]));
    assert_eq!(setup.svm.get_account(&setup.buffer), Some(buffer_before));
}

/// The set resizes the metadata account and adds no lamports. An IDL that grows the account past its
/// rent-exempt balance fails in the simulation.
#[test]
fn a_larger_idl_fails_without_the_rent_of_the_growth() {
    let mut setup = setup(LOADER).unwrap();
    let mut buffer = setup.svm.get_account(&setup.buffer).unwrap();
    buffer.data.extend_from_slice(&[b'x'; 1_000]);
    buffer.lamports = setup.svm.minimum_balance_for_rent_exemption(buffer.data.len());
    setup.svm.set_account(setup.buffer, buffer).unwrap();

    let failed = prepare(&setup.svm, &setup.documents);

    assert!(
        matches!(&failed, Err(PlanError::Simulation { error, .. }) if error.contains("InsufficientFundsForRent")),
        "{failed:?}"
    );
}

fn canonical_metadata(setup: &Setup) -> Address {
    let seed = *b"idl\0\0\0\0\0\0\0\0\0\0\0\0\0";

    Address::find_program_address(&[setup.program.as_ref(), &seed], &PROGRAM_METADATA).0
}
